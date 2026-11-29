//! Localize known diagnostics without changing paths or provider-authored details.
use crate::Language;
mod patterns {
    include!("diagnostic_patterns.rs");
}
pub fn diagnostic(language: Language, message: &str) -> String {
    let translated = language.text(message);
    if translated != message {
        return translated.into();
    }
    if let Some((binary, detail)) = message
        .strip_prefix("Cannot start ")
        .and_then(|s| s.split_once(". Install the CLI, sign in and verify the executable path."))
    {
        return language.format(
            "Cannot start {0}. Install the CLI, sign in and verify the executable path.{1}",
            &[binary.into(), detail.into()],
        );
    }
    for &(prefix, suffix) in patterns::PATTERNS {
        if let Some(detail) = message
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
        {
            let key = format!("{prefix}{{0}}{suffix}");
            return language.format(&key, &[diagnostic(language, detail)]);
        }
    }
    if let Some((summary, detail)) = message.split_once(": ") {
        let translated = language.text(summary);
        if translated != summary {
            return format!("{translated}: {}", diagnostic(language, detail));
        }
    }
    message.into()
}
