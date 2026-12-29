//! Components: props in, events out. They never fetch, never read a store, never decide (`scripts/page-rules.sh`).

pub mod answer_buttons;
pub mod base;
pub mod facts_list;
pub mod pair_panel;
pub mod parts_view;
pub mod question_card;
pub mod sheet_view;
pub mod status_line;

pub use answer_buttons::AnswerButtons;
pub use facts_list::FactsList;
pub use pair_panel::PairPanel;
pub use parts_view::PartsView;
pub use question_card::QuestionCard;
pub use sheet_view::SheetView;
pub use status_line::StatusLine;
