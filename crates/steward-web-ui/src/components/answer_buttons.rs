//! No is always one click. Yes waits until the command was read to its end, the tab is paired, and the question is one
//! a click may answer (D133); the helper checks all of that again.

use leptos::prelude::*;

use crate::{
    components::base::{Button, button::Tone},
    labels,
};

#[component]
pub fn AnswerButtons(
    no: String,
    yes: String,
    /// A click may give this yes.
    answerable: bool,
    #[prop(into)] paired: Signal<bool>,
    #[prop(into)] settled: Signal<bool>,
    #[prop(into)] read: Signal<bool>,
    /// `(yes, words)`
    on_answer: Callback<(bool, Option<String>)>,
) -> impl IntoView {
    let writing = RwSignal::new(false);
    let words = RwSignal::new(String::new());
    let yes_on = Signal::derive(move || {
        answerable && paired.get() && settled.get() && read.get() && !writing.get()
    });
    let has_words = Signal::derive(move || !words.get().trim().is_empty());
    view! {
        <div class="answer-buttons">
            <Show when=move || writing.get()>
                <textarea class="answer-buttons__words" rows="3" aria-label=labels::WORDS
                    prop:value=move || words.get()
                    on:input=move |ev| words.set(event_target_value(&ev))></textarea>
            </Show>
            <div class="answer-buttons__row">
                <Show when=move || !writing.get()
                    fallback=move || view! {
                        <Button label=labels::BACK on_press=Callback::new(move |()| writing.set(false))/>
                        <Button label=labels::SEND_WORDS enabled=has_words
                            on_press=Callback::new(move |()| on_answer.run((false, Some(words.get_untracked()))))/>
                    }>
                    <Button label=labels::WORDS on_press=Callback::new(move |()| writing.set(true))/>
                    <Button label=no.clone() on_press=Callback::new(move |()| on_answer.run((false, None)))/>
                    <Button label=yes.clone() tone=Tone::Strong enabled=yes_on
                        on_press=Callback::new(move |()| on_answer.run((true, None)))/>
                </Show>
            </div>
            <Show when=move || !answerable>
                <p class="answer-buttons__why">{labels::NEEDS_TOUCH}</p>
            </Show>
            <Show when=move || answerable && !paired.get()>
                <p class="answer-buttons__why">{labels::PAIR_FIRST}</p>
            </Show>
        </div>
    }
}
