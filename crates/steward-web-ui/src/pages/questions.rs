//! A page reads the stores and lays out components. It holds no decision of its own.

use leptos::prelude::*;
use steward_wire::Asked;

use crate::{
    components::{PairPanel, QuestionCard, StatusLine},
    labels,
    state::{
        pairing::{Pair, PairStore},
        questions::{Link, QuestionsStore},
    },
};

#[component]
pub fn QuestionsPage() -> impl IntoView {
    let pairing = PairStore::start();
    let store = QuestionsStore::start(pairing.on_passkeys());
    let status = Signal::derive(move || match store.link.get() {
        Link::Connecting => labels::CONNECTING,
        Link::Connected => labels::CONNECTED,
        Link::Lost => labels::RECONNECTING,
        Link::NoToken => labels::NO_TOKEN,
    });
    let warn = Signal::derive(move || store.link.get() != Link::Connected);
    let paired = pairing.paired();
    let pair_text = Signal::derive(move || match pairing.pair.get() {
        Pair::Checking => labels::PAIR_CHECKING,
        Pair::Failed | Pair::Ready => labels::PAIR_NOT_YET,
        Pair::NoKey => labels::NO_TAB_KEY,
        Pair::Pairing => labels::PAIR_WAIT,
        Pair::Paired => labels::PAIRED,
        Pair::NoPasskey | Pair::Adding => labels::NO_PASSKEY,
        Pair::Approve => labels::APPROVE_AT_MAC,
    });
    let pair_action = Signal::derive(move || match pairing.pair.get() {
        Pair::Ready => Some(labels::PAIR_BUTTON),
        Pair::NoPasskey => Some(labels::ADD_PASSKEY),
        Pair::Failed => Some(labels::TRY_AGAIN),
        _ => None,
    });
    let pair_problem = Signal::derive(move || match pairing.pair.get() {
        Pair::Failed => pairing.problem.get().or(Some(labels::PAIR_FAILED)),
        _ => pairing.problem.get(),
    });
    let on_answer = store.answer(paired);
    view! {
        <main class="questions-page">
            <header class="questions-page__head">
                <p class="questions-page__brand">{labels::BRAND}</p>
                <StatusLine text=status warn=warn/>
            </header>
            <Show when=move || store.link.get() != Link::NoToken>
                <PairPanel text=pair_text action=pair_action problem=pair_problem paired=paired asking_code=Signal::derive(move || pairing.pair.get() == Pair::Approve) code=pairing.code code_sent=pairing.code_sent on_send_code=pairing.send_code() on_press=pairing.press()/>
            </Show>
            <Show when=move || store.notice.get().is_some()>
                <p class="questions-page__notice" role="status">{move || store.notice.get().unwrap_or_default()}</p>
            </Show>
            <Show when=move || store.open.get().is_empty() && store.link.get() == Link::Connected>
                <p class="questions-page__empty">{labels::EMPTY}</p>
            </Show>
            <section class="questions-page__list">
                <For
                    each=move || store.open.get()
                    key=|q: &Asked| q.id.clone()
                    children=move |q: Asked| {
                        let left = store.left(q.expires);
                        view! { <QuestionCard asked=q left=left paired=paired settled=store.settled on_answer=on_answer/> }
                    }
                />
            </section>
        </main>
    }
}
