//! What the person fills in: a pick is one choice of several, ticks are any of several. They start as the sheet says.
//! A value is never typed here.

use leptos::prelude::*;
use steward_wire::{Choices, Part};

use crate::labels;

#[component]
pub fn PartsView(
    /// Names the radio groups, so two questions never share one.
    group: String,
    parts: Vec<Part>,
    #[prop(into)] chosen: Signal<Choices>,
    /// `(part id, value)`
    on_pick: Callback<(String, String)>,
    /// `(part id, value, ticked)`
    on_tick: Callback<(String, String, bool)>,
) -> impl IntoView {
    parts
        .into_iter()
        .map(|p| match p {
            Part::Pick { id, label, choices, .. } => {
                let name = format!("{group}-{id}");
                view! {
                    <fieldset class="parts-view">
                        <legend>{label}</legend>
                        {choices.into_iter().map(|c| {
                            let (id, id2, value, value2) = (id.clone(), id.clone(), c.value.clone(), c.value.clone());
                            let on = move || chosen.get().picks.get(&id).is_some_and(|v| *v == value);
                            view! {
                                <label class="parts-view__choice">
                                    <input type="radio" name=name.clone() prop:checked=on
                                        on:change=move |_| on_pick.run((id2.clone(), value2.clone()))/>
                                    <span>{c.label}</span>
                                    <small>{c.note}</small>
                                </label>
                            }
                        }).collect_view()}
                    </fieldset>
                }.into_any()
            }
            Part::Ticks { id, label, choices, .. } => view! {
                <fieldset class="parts-view">
                    <legend>{label}</legend>
                    {choices.into_iter().map(|c| {
                        let (id, id2, value, value2) = (id.clone(), id.clone(), c.value.clone(), c.value.clone());
                        let on = move || chosen.get().ticks.get(&id).is_some_and(|v| v.contains(&value));
                        view! {
                            <label class="parts-view__choice">
                                <input type="checkbox" prop:checked=on
                                    on:change=move |ev| on_tick.run((id2.clone(), value2.clone(), event_target_checked(&ev)))/>
                                <span>{c.label}</span>
                                <small>{c.note}</small>
                            </label>
                        }
                    }).collect_view()}
                </fieldset>
            }.into_any(),
            Part::Value { label } => view! {
                <fieldset class="parts-view"><legend>{label}</legend><p>{labels::VALUE_HERE_NEVER}</p></fieldset>
            }.into_any(),
            Part::Words { .. } => ().into_any(),
        })
        .collect_view()
}
