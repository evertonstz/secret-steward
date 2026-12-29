use leptos::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Strong,
}

#[component]
pub fn Button(
    #[prop(into)] label: String,
    on_press: Callback<()>,
    #[prop(into, default = Signal::stored(true))] enabled: Signal<bool>,
    #[prop(default = Tone::Plain)] tone: Tone,
) -> impl IntoView {
    let class = match tone {
        Tone::Plain => "button",
        Tone::Strong => "button button--strong",
    };
    view! {
        <button class=class type="button" disabled=move || !enabled.get() on:click=move |_| on_press.run(())>
            {label}
        </button>
    }
}
