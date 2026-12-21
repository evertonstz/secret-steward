#!/usr/bin/env bash
# PreToolUse(Bash) guard. Reads the hook JSON on stdin; exit 2 + stderr reason blocks the call.
# Work and commit directly on main, so `git commit` on main and plain `git push` to main are allowed.
# Blocks: skipping the git hooks (--no-verify, commit -n, core.hooksPath, LEFTHOOK=0, LEFTHOOK_EXCLUDE, LEFTHOOK_CONFIG),
# uninstalling or deleting them, any force push to main/master
# (--force, --force-with-lease, --force-if-includes, -f, +refspec, or a forced push of the current main branch), deleting
# main/master, and git push --mirror/--all/--branches. Best effort: it parses text, not shell semantics.
# scripts/check-guard holds the commands it must stop and let through: add one there for every change here.
set -u
input="$(cat)"
cmd="$(printf '%s' "$input" | jq -r '.tool_input.command // empty' 2>/dev/null || true)"
[ -z "$cmd" ] && exit 0

block() { echo "guard-git: blocked: $1." >&2; exit 2; }
branch() { git symbolic-ref --short HEAD 2>/dev/null || true; }

GIT='(^|[[:space:]]|/)git([[:space:]]+-[^[:space:]]+([[:space:]]+[^[:space:]-][^[:space:]]*)?)*[[:space:]]+'

# Split on && || ; | and newlines so each git invocation is checked on its own.
while IFS= read -r seg; do
  # What stands in quotes is mostly a message: a short option is looked for outside them.
  bare="$(printf '%s' "$seg" | sed -E "s/'[^']*'//g; s/\"[^\"]*\"//g")"
  seg="$(printf '%s' "$seg" | tr -d "\"'()")"
  # Set for the whole shell, or in front of any command.
  [[ "$seg" =~ ^[[:space:]]*(export[[:space:]]+)?LEFTHOOK=(0|false) || "$bare" =~ LEFTHOOK_(EXCLUDE|CONFIG)= ]] &&
    block "this LEFTHOOK variable skips the git hooks"
  [[ "$bare" =~ (^|[[:space:]]|/)lefthook[[:space:]]+uninstall ]] && block "lefthook uninstall removes the git hooks"
  [[ "$bare" =~ (^|[[:space:]]|/)(rm|mv|chmod)[[:space:]].*\.git/hooks ]] && block "this takes the git hooks away"
  [[ "$seg" =~ (^|[[:space:]]|/)git[[:space:]] ]] || continue

  # git takes the beginning of a long option when it fits only one.
  [[ "$seg" =~ --no-veri ]] && block "--no-verify skips the git hooks"
  [[ "$seg" =~ core\.hooks[Pp]ath ]] && block "core.hooksPath skips the git hooks"
  [[ "$seg" =~ LEFTHOOK=(0|false) ]] && block "LEFTHOOK=0 skips the git hooks"
  [[ "$bare" =~ ${GIT}commit[[:space:]] && "$bare" =~ [[:space:]]-[aeiopqsvz]*n ]] &&
    block "commit -n skips the git hooks"

  if [[ "$seg" =~ ${GIT}push([[:space:]]|$) ]]; then
    [[ "$seg" =~ [[:space:]]--(mi[a-z]*|all?|br[a-z]*)([^a-z-]|$) ]] && block "git push --mirror/--all/--branches"

    # Forced push: --force, --force-with-lease, --force-if-includes, short -f (alone or bundled), or +refspec.
    force=0
    [[ "$seg" =~ (^|[[:space:]])--force ]] && force=1
    [[ "$seg" =~ (^|[[:space:]])-[[:alpha:]]*f[[:alpha:]]*([[:space:]]|$) ]] && force=1
    [[ "$seg" =~ (^|[[:space:]])\+[^[:space:]]+ ]] && force=1

    # main/master as a ref or refspec destination: `origin main`, `HEAD:main`, `+main`, `refs/heads/main`
    to_main=0
    [[ "$seg" =~ (^|[[:space:]:+/])(main|master)([[:space:]]|$) ]] && to_main=1
    # `git push` with no explicit refspec pushes the current branch
    case "$(branch)" in
      main|master)
        words="$(printf '%s' "$seg" | sed -E 's/.*[[:space:]]push//' | tr ' ' '\n' | grep -vc '^-' || true)"
        [ "${words:-0}" -lt 2 ] && to_main=1
        [[ "$seg" =~ [[:space:]]\+?(HEAD|@)([[:space:]]|$) ]] && to_main=1
        ;;
    esac

    [ "$to_main" = 1 ] && [ "$force" = 1 ] && block "force push to main/master"
    [ "$to_main" = 1 ] && [[ "$seg" =~ [[:space:]](--de[a-z]*|-d)([[:space:]]|$) ]] && block "deleting main/master"
    [[ "$seg" =~ (^|[[:space:]]):(refs/heads/)?(main|master)([[:space:]]|$) ]] && block "deleting main/master"
  fi

done < <(printf '%s\n' "$cmd" | sed -E 's/(&&|\|\||;|\|)/\n/g')

exit 0
