//! One question. Knows nothing of the network or of other questions. It holds what the person picked and ticked until
//! they answer.

use leptos::prelude::*;
use steward_wire::{Asked, Choices, Needs};

use crate::{
    choices::{self, Reply},
    components::{AnswerButtons, FactsList, PartsView, SheetView, sheet_view::ReadFirst},
    labels,
};

#[component]
pub fn QuestionCard(
    asked: Asked,
    #[prop(into)] left: Signal<u64>,
    #[prop(into)] paired: Signal<bool>,
    /// False for a moment after the list of questions changed.
    #[prop(into)]
    settled: Signal<bool>,
    /// `(id, reply)`: the page decides what to do with it.
    on_answer: Callback<(String, Reply)>,
) -> impl IntoView {
    let s = asked.sheet;
    let read = RwSignal::new(s.body.is_none());
    let chosen = RwSignal::new(choices::defaults(&s.parts));
    let parts = StoredValue::new(s.parts.clone());
    let id = asked.id.clone();
    let on = Callback::new(move |(yes, words): (bool, Option<String>)| {
        let choices = if yes {
            chosen.get_untracked()
        } else {
            Choices::default()
        };
        on_answer.run((
            id.clone(),
            Reply {
                yes,
                words,
                choices,
            },
        ));
    });
    let on_pick = Callback::new(move |(part, value): (String, String)| {
        parts.with_value(|parts| chosen.update(|c| choices::pick(c, parts, &part, &value)));
    });
    let on_tick = Callback::new(move |(part, value, on): (String, String, bool)| {
        parts.with_value(|parts| chosen.update(|c| choices::tick(c, parts, &part, &value, on)));
    });
    let has_body = s.body.is_some();
    view! {
        <article class="question-card">
            <header class="question-card__head">
                <h2 class="question-card__title">{s.title}</h2>
                <p class="question-card__left">{move || left.get()}{labels::LEFT}</p>
            </header>
            {(!s.secret.is_empty()).then(|| view! {
                <p class="question-card__secret"><code>{s.secret}</code>" · "{s.level}</p>
            })}
            {(!s.asked_by.is_empty()).then(|| view! { <p class="question-card__by">{s.asked_by}</p> })}
            <FactsList facts=s.facts findings=s.findings/>
            {s.body.map(|body| view! {
                <SheetView body=body detail=s.detail colors=asked.colors.clone() on_read_to_end=Callback::new(move |()| read.set(true))/>
            })}
            <Show when=move || has_body && !read.get()><ReadFirst/></Show>
            <PartsView group=asked.id.clone() parts=s.parts chosen=chosen on_pick=on_pick on_tick=on_tick/>
            {(!s.note.is_empty()).then(|| view! { <p class="question-card__note">{s.note}</p> })}
            <AnswerButtons no=s.no yes=s.yes answerable={s.needs == Needs::Click} paired=paired settled=settled read=read on_answer=on/>
        </article>
    }
}
