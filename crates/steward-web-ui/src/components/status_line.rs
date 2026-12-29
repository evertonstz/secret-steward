use leptos::prelude::*;

#[component]
pub fn StatusLine(
    #[prop(into)] text: Signal<&'static str>,
    #[prop(into)] warn: Signal<bool>,
) -> impl IntoView {
    view! {
        <p class="status-line" class:status-line--warn=move || warn.get() role="status">
            <span class="status-line__dot"></span>
            {move || text.get()}
        </p>
    }
}
