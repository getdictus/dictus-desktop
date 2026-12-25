//! What happens to an engine's transcript before the user gets it: custom words,
//! hesitation filter, then dictated punctuation.

use crate::audio_toolkit::{apply_custom_words, base_language, filter_transcription_output};
use crate::settings::AppSettings;
use crate::spoken_punctuation;

/// How the engine produced the transcript.
pub struct EngineRun<'a> {
    /// The language the engine was asked for, `"auto"` when it was left to guess.
    pub language: &'a str,
    /// The transcript is an English translation of the speech.
    pub translated: bool,
    /// The engine already got the custom words as a prompt.
    pub knows_custom_words: bool,
}

pub fn clean(raw: &str, run: &EngineRun, settings: &AppSettings) -> String {
    let corrected = if settings.custom_words.is_empty() || run.knows_custom_words {
        raw.to_string()
    } else {
        apply_custom_words(
            raw,
            &settings.custom_words,
            settings.word_correction_threshold,
        )
    };

    let filtered = filter_transcription_output(
        &corrected,
        filter_language(run, &settings.app_language),
        &settings.custom_filler_words,
        &settings.custom_words,
    );

    spoken_punctuation::apply(&filtered, run.language, run.translated)
}

/// The language whose hesitations leave the transcript. When the engine was left to guess,
/// the app language stands in: "um" is a word in German and Portuguese. An app in French
/// or English keeps `"auto"`, which removes the hesitations of both.
fn filter_language<'a>(run: &EngineRun<'a>, app_language: &'a str) -> &'a str {
    if run.translated {
        "en"
    } else if run.language == "auto" && !matches!(base_language(app_language), "fr" | "en") {
        app_language
    } else {
        run.language
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::get_default_settings;

    fn settings(app_language: &str) -> AppSettings {
        AppSettings {
            app_language: app_language.to_string(),
            ..get_default_settings()
        }
    }

    fn dictate(raw: &str, language: &str, settings: &AppSettings) -> String {
        let run = EngineRun {
            language,
            translated: false,
            knows_custom_words: false,
        };
        clean(raw, &run, settings)
    }

    #[test]
    fn french_dictation_with_the_app_in_english_loses_its_euh() {
        assert_eq!(
            dictate("Je pense euh que oui.", "fr", &settings("en")),
            "Je pense que oui."
        );
    }

    #[test]
    fn french_dictation_with_the_app_in_french_loses_its_euh() {
        assert_eq!(
            dictate("Je pense euh que oui.", "fr", &settings("fr")),
            "Je pense que oui."
        );
    }

    #[test]
    fn english_dictation_with_the_app_in_french_loses_its_um() {
        assert_eq!(
            dictate("I think um it works.", "en", &settings("fr")),
            "I think it works."
        );
    }

    #[test]
    fn auto_language_removes_french_and_english_hesitations() {
        for app_language in ["en", "en-US", "fr", "fr-CA"] {
            assert_eq!(
                dictate("Je pense euh que um oui.", "auto", &settings(app_language)),
                "Je pense que oui.",
                "app in {app_language}"
            );
        }
    }

    #[test]
    fn auto_language_with_the_app_in_another_language_uses_its_list() {
        for (app_language, raw, expected) in [
            ("pt", "Eu tenho um gato.", "Eu tenho um gato."),
            ("pt-BR", "Eu tenho um gato.", "Eu tenho um gato."),
            ("de", "Wir treffen uns um neun.", "Wir treffen uns um neun."),
            (
                "de",
                "Wir treffen uns ähm um neun.",
                "Wir treffen uns um neun.",
            ),
            ("es", "Creo ehm que sí.", "Creo que sí."),
            ("ru", "Я хм думаю.", "Я думаю."),
        ] {
            assert_eq!(
                dictate(raw, "auto", &settings(app_language)),
                expected,
                "app in {app_language}"
            );
        }
    }

    #[test]
    fn a_selected_language_decides_alone() {
        for app_language in ["en", "fr", "pt", "de"] {
            let settings = settings(app_language);
            assert_eq!(dictate("Je euh pense.", "fr", &settings), "Je pense.");
            assert_eq!(dictate("I um think.", "en", &settings), "I think.");
            assert_eq!(dictate("Tenho um gato.", "pt", &settings), "Tenho um gato.");
        }
    }

    #[test]
    fn hm_treasury_stays() {
        for language in ["en", "auto"] {
            assert_eq!(
                dictate("Um, HM Treasury said so.", language, &settings("en")),
                "HM Treasury said so."
            );
        }
    }

    #[test]
    fn portuguese_dictation_with_the_app_in_english_keeps_um() {
        assert_eq!(
            dictate("Eu tenho um gato.", "pt", &settings("en")),
            "Eu tenho um gato."
        );
    }

    #[test]
    fn a_translated_transcript_is_filtered_as_english() {
        let run = EngineRun {
            language: "pt",
            translated: true,
            knows_custom_words: true,
        };
        assert_eq!(
            clean("I have um a cat.", &run, &settings("pt")),
            "I have a cat."
        );
    }

    #[test]
    fn a_custom_word_that_looks_like_a_hesitation_stays() {
        let settings = AppSettings {
            custom_words: vec!["Hum".to_string()],
            ..settings("fr")
        };
        assert_eq!(
            dictate("Ouvre Hum euh maintenant.", "fr", &settings),
            "Ouvre Hum maintenant."
        );
    }

    #[test]
    fn the_custom_filler_list_still_decides() {
        let with_list = |list: &[&str]| AppSettings {
            custom_filler_words: Some(list.iter().map(|w| w.to_string()).collect()),
            ..settings("en")
        };
        let raw = "Je pense euh genre que oui.";
        assert_eq!(
            dictate(raw, "fr", &with_list(&["genre"])),
            "Je pense euh que oui."
        );
        assert_eq!(dictate(raw, "fr", &with_list(&[])), raw);
    }

    #[test]
    fn only_hesitations_give_an_empty_transcript() {
        for language in ["fr", "auto"] {
            assert_eq!(dictate("Euh... hum.", language, &settings("en")), "");
        }
    }
}
