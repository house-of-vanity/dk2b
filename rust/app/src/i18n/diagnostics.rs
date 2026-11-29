pub use dk2b_locales::diagnostic;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    #[test]
    fn localizes_application_errors_and_keeps_provider_details_and_paths() {
        assert_eq!(
            diagnostic(
                Language::Russian,
                "AI server returned HTTP 401: invalid_api_key"
            ),
            "Сервер ИИ вернул HTTP 401: invalid_api_key"
        );
        let error = r"Cannot start C:\Program Files\my-cli.exe. Install the CLI, sign in and verify the executable path.: Access denied";
        let translated = diagnostic(Language::Russian, error);
        assert!(translated.contains(r"C:\Program Files\my-cli.exe"));
        assert!(translated.contains("Проверьте") || translated.contains("проверьте"));
        assert!(translated.ends_with("Access denied"));
        assert_eq!(diagnostic(Language::English, error), error);
    }
}
