use leptos::prelude::*;
use steward_wire::{Fact, Finding, Tone};

use crate::labels;

#[component]
pub fn FactsList(facts: Vec<Fact>, findings: Vec<Finding>) -> impl IntoView {
    view! {
        <dl class="facts-list">
            {facts.into_iter().map(|f| view! {
                <div class="facts-list__row">
                    <dt>{f.label}</dt>
                    <dd>{f.text}{f.claude.then(|| view! { <span class="facts-list__by">{labels::BY_CLAUDE}</span> })}</dd>
                </div>
            }).collect_view()}
        </dl>
        {(!findings.is_empty()).then(|| view! {
            <ul class="facts-list__findings">
                {findings.into_iter().map(|f| {
                    let tone = match f.tone { Tone::Bad => "bad", Tone::Unsure => "unsure", Tone::Note => "note" };
                    view! { <li class=format!("facts-list__finding facts-list__finding--{tone}")><b>{f.label}</b>" "{f.text}</li> }
                }).collect_view()}
            </ul>
        })}
    }
}
