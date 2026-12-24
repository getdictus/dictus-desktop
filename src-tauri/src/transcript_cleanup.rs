//! What happens to an engine's transcript before the user gets it: custom words,
//! hesitation filter, then dictated punctuation.

use crate::audio_toolkit::{apply_custom_words, filter_transcription_output};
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
        if run.translated { "en" } else { run.language },
        &settings.custom_filler_words,
        &settings.custom_words,
    );

    spoken_punctuation::apply(&filtered, run.language, run.translated)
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
        for app_language in ["en", "fr", "de"] {
            assert_eq!(
                dictate("Je pense euh que um oui.", "auto", &settings(app_language)),
                "Je pense que oui.",
                "app in {app_language}"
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
