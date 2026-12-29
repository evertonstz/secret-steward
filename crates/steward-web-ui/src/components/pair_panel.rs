//! Whether this tab is paired, and the one thing to do next. The page says which words and which button.

use leptos::prelude::*;

use crate::{
    components::base::{Button, button::Tone},
    labels,
};

#[component]
pub fn PairPanel(
    #[prop(into)] text: Signal<&'static str>,
    /// The button's words, when there is something to press.
    #[prop(into)]
    action: Signal<Option<&'static str>>,
    #[prop(into)] problem: Signal<Option<&'static str>>,
    #[prop(into)] paired: Signal<bool>,
    /// While the Mac asks about a new passkey: the field for its code (D154).
    #[prop(into)]
    asking_code: Signal<bool>,
    code: RwSignal<String>,
    #[prop(into)] code_sent: Signal<bool>,
    on_send_code: Callback<()>,
    on_press: Callback<()>,
) -> impl IntoView {
    view! {
        <section class="pair-panel" class:pair-panel--paired=move || paired.get() aria-live="polite">
            <p class="pair-panel__title">{labels::PAIR_TITLE}</p>
            <p class="pair-panel__text">{move || text.get()}</p>
            <Show when=move || asking_code.get() && !code_sent.get()>
                <input class="pair-panel__code" type="text" inputmode="text" autocomplete="off" spellcheck="false"
                    aria-label=labels::CODE_FIELD placeholder=labels::CODE_FIELD maxlength="16"
                    prop:value=move || code.get() on:input=move |ev| code.set(event_target_value(&ev))/>
                <Button label=labels::SEND_CODE on_press=on_send_code enabled=Signal::derive(move || code.get().trim().len() >= 8)/>
            </Show>
            <Show when=move || asking_code.get() && code_sent.get()>
                <p class="pair-panel__text">{labels::CODE_SENT}</p>
            </Show>
            {move || problem.get().map(|p| view! { <p class="pair-panel__problem">{p}</p> })}
            {move || action.get().map(|a| view! { <Button label=a tone=Tone::Strong on_press=on_press/> })}
        </section>
    }
}
