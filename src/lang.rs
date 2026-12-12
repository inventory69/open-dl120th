//! The window's language: German on a German system, English elsewhere.
//! Both texts stand side by side where they are used.

use std::cell::Cell;

thread_local! {
    /// Per thread: the window runs on one (tasks take it along), and tests
    /// show it in either language side by side. German until set.
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
}

pub fn english() -> bool {
    ENGLISH.with(Cell::get)
}

pub fn set_english(on: bool) {
    ENGLISH.with(|e| e.set(on));
}

/// `de` or `en`, in the window's language.
pub fn pick(de: &'static str, en: &'static str) -> &'static str {
    if english() { en } else { de }
}

/// `tr!("… {x} …", "… {x} …")`: the German or English text, formatted.
macro_rules! tr {
    ($de:literal, $en:literal) => {
        if $crate::lang::english() { std::fmt::format(format_args!($en)) } else { std::fmt::format(format_args!($de)) }
    };
}
pub(crate) use tr;
