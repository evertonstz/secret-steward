//! The localhost page's browser half (D143). Layers, one direction: wire → api → state → view
//! (`components`, `pages`). `scripts/page-rules.sh` checks the direction and the style rules.

mod api;
mod choices;
mod components;
mod labels;
mod pages;
mod state;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(pages::questions::QuestionsPage);
}
