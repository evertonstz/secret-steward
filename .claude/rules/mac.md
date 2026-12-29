---
paths: ["crates/steward-mac/**"]
---
# Mac part rules
- The Swift half does only what needs Apple's Swift APIs: windows, LocalAuthentication, CryptoKit, code signing. Decisions stay in the core, and so does what a request looks like in words (`Sheet`).
- Every Swift function Rust calls starts with `ss_`, takes numbers, buffers and plain functions, and hands memory back only through `give` and `ss_free`.
- Every unsafe block says why it is sound.

## What the person sees is what runs
- A window shows the request's own text whole: a long command scrolls and its line count is shown. Only runs of more than 2 blank lines are shortened, with a note saying so; the approved text keeps every byte.
- Text that is not ours is drawn with `text(…)`, with `drawn(…)` in SwiftUI, or in a `CommandBox`: all force it from left to right. A Hebrew or Arabic letter would turn a line around.
- Only the command may have line breaks (`one_line` for the rest), and a card higher than the screen is not shown: what stands above the command must never push it out of sight.
- Nothing from the environment is shown as a fact or decides where something is kept. Two names pass through it: `SHELL`, one of three fixed paths, and the program found on `PATH`, shown as the full path it resolved to.
- Colours (`crates/steward-paint`, D70, the same for every place) help to read a command and decide nothing. They never change its text, never make a part hard to read (a comment is bright too), and when they fail or take long the command is shown plain. The highlighter is Rust only: it reads hostile text beside open secrets.
- What the checks found stands apart from the facts, and a model's words say so.

## A yes is meant for this request
- Where a click is enough, only `YesButton` says yes, and only for a press that macOS reports as hardware (D84). A press that another program posted turns the question into one for a touch.
- The window with the secrets (`Browser.swift`) decides nothing and holds no value. Each button sends one ordinary request, and the helper asks about it like about any other.
- `AskPanel.check` is the only place that turns Touch ID on: our window in front, the whole card uncovered (`Cover`) and in sight for a second. A finger still on the sensor from another question must not answer this one.
- A command that does not fit is read to its end before anything can allow it: `CommandBox.isUnread` keeps Touch ID and the password off. Only scrolling after the first layout counts.
- The Mac password is typed in macOS's own box only. No window of ours asks for it.
- An approved `LAContext` must never open a second prompt (`interactionNotAllowed`) and is used up by one `ss_open`.

## Manners
- A question grows out of the notch (`Island`), or out of the top edge where there is none. With "Reduce motion" nothing moves.
- Only `Focus` (`crates/steward-mac/swift/Focus.swift`) brings our windows to the front and gives the place back to the app before them. No caller of a window knows about it. A window that timed out never gives it back: the rest of a half-typed value or password would land in that app.
- Tests never show a window or a prompt. `just try-window` does, by hand, with a made-up key. After a change to what is drawn, look at a picture of it too.
