---
paths: ["crates/steward-mac/**"]
---
# Mac part rules
- The Swift half does only what needs Apple's Swift APIs: windows, LocalAuthentication, CryptoKit, code signing. Decisions stay in the core.
- Every Swift function Rust calls starts with `ss_`, takes plain numbers and buffers, and hands memory back only through `give` and `ss_free`.
- Every unsafe block says why it is sound.
- A window shows the request's own text whole: a long command scrolls and its line count is shown. Only runs of more than 2 blank lines are shortened, with a note saying so; the approved text keeps every byte.
- Touch ID works only while the window is in front.
- Only `Focus` (`swift/Focus.swift`) brings our windows to the front and gives the place back to the app before them. No caller of a window knows about it. A window that timed out never gives it back: the rest of a half-typed value or password would land in that app.
- An approved `LAContext` must never open a second prompt (`interactionNotAllowed`) and is used up by one `ss_open`.
- Tests never show a window or a prompt. `just try-window` does, by hand, with a made-up key.
