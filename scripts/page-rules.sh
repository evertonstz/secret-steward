#!/usr/bin/env bash
# The rules of the browser page (crates/steward-web-ui, D143). Each prints what broke it; any break fails. Text checks,
# like the prototype's: the layers wire → api → state → view, the page's own words in labels.rs, and CSS that sizes
# nothing by hand and takes its colours from tokens.css.
set -u
cd "$(dirname "$0")/../crates/steward-web-ui" || exit 1
fail=0
bad() { echo "RULE BROKEN: $1"; echo "$2" | sed 's/^/  /'; fail=1; }

# Every check needs files to read: a renamed folder must not make them all pass.
for d in src/api.rs src/labels.rs src/components src/pages src/state styles/tokens.css index.html; do
  [ -e "$d" ] || bad "a checked path is missing" "$d"
done

# Components never fetch, never read a store, never reach the window or the browser's crypto and passkeys.
out=$(grep -rnE 'api::|state::|web_sys::|js_sys::|use_context|gloo_net|EventSource|spawn_local' src/components) && bad "components fetch, read state or reach the browser" "$out"
# Pages lay out components; the network, crypto and passkeys are api's.
out=$(grep -rnE 'api::|web_sys::|gloo_net|spawn_local' src/pages) && bad "a page reaches past its stores" "$out"
# Only api.rs talks to the network, to WebCrypto and to passkeys.
out=$(grep -rnlE 'gloo_net|EventSource|fetch\(|SubtleCrypto|subtle\(|credentials\(|CredentialsContainer' src | grep -v '^src/api.rs$') && bad "network, crypto or passkeys outside api.rs" "$out"
# The tab key lives in memory only (D161): Zen writes a stored WebCrypto key to disk in the clear. The one thing kept is
# the link key, in this tab's session storage, by api.rs, so a reload keeps its link and pairs again.
out=$(grep -rnE 'IndexedDb|indexed_db|indexedDB|Idb[A-Z]|local_storage|localStorage|[Cc]ookie' src) && bad "browser storage (the tab key lives in memory only)" "$out"
out=$(grep -rnlE 'session_storage|sessionStorage' src | grep -v '^src/api.rs$') && bad "session storage outside api.rs" "$out"
# The page's own words live in labels.rs; a sentence in a view is a sign of text the core should have written.
out=$(grep -rnE '"[A-Z][a-z]+ [a-z]+[^"]*"' src/components src/pages src/state) && bad "a sentence outside labels.rs" "$out"
# Sizes are not hard-coded: no px but 1px/2px lines, no screen-width media queries, no fixed width or height.
css=$(find src -name '*.css' | sort)
out=$(grep -nE '[0-9.]+px' $css | grep -vE '(^|[^0-9.])[12]px') && bad "px in component CSS" "$out"
out=$(grep -nE '@media[^{]*(min|max)-(width|height)' $css styles/base.css) && bad "screen-width media query (use a container query)" "$out"
out=$(grep -nE '(^|[^-])(width|height)\s*:' $css) && bad "fixed width or height (use inline-size, min(), max())" "$out"
# Colours only from tokens.css.
out=$(grep -nE '#[0-9a-fA-F]{3,8}\b|rgba?\(|hsla?\(' $css styles/base.css) && bad "a colour outside tokens.css" "$out"
# Every stylesheet is in the page: one that is not linked is a rule nobody sees.
for f in $css styles/*.css; do
  grep -q "href=\"$f\"" index.html || bad "a stylesheet index.html does not link" "$f"
done
# Nothing loaded from outside the helper.
out=$(grep -rnE 'https?://' index.html src styles) && bad "an outside URL" "$out"

[ $fail = 0 ] && echo "All page rules hold."
exit $fail
