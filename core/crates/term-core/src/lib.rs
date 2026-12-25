mod complete;
mod highlight;
mod shell;
mod theme;

pub use complete::{complete, complete_paths, Completion, HistoryItem, PathEntry, PathQuery, SnippetItem, Suggestion, SuggestionKind};
pub use highlight::{Painter, default_rules, HighlightRule, Highlighter, Span};
pub use shell::{integrated_shell, is_password_prompt, LineTracker, ProgramState, ShellEvent, ShellTracker};
pub use theme::{builtin_themes, contrast, import_theme, ThemeColors};

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!();
