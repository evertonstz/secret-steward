export const DESCRIPTION_MAX = 160

/** What the model reads in the tool description: how to write the description of a secret (D18, D19). */
export const DESCRIPTION_GUIDE =
  `description: one line, at most ${DESCRIPTION_MAX} characters, saying what the credential is for and which service it belongs to, so a later session knows when to use it. How it may be used (a branch it must not touch, a host it must not reach) goes in a rule, not here: call add_rule. Example: "GitHub token with repo scope for the plugins-monorepo; use for gh and the GitHub API." Never put the value, a fragment of it or an example of its shape in the description.`
