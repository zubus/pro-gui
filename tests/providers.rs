use pro_gui::models::{GeminiStorage, RunMode};
use pro_gui::providers::*;

#[test]
fn each_models_prefix_routes_it_to_its_api() {
    assert_eq!(Provider::of("gemini-4-neon"), Provider::Gemini);
    assert_eq!(Provider::of("gemini-4-carbon"), Provider::Gemini);
    assert_eq!(Provider::of("gemini-4-argon"), Provider::Gemini);
    assert_eq!(Provider::of("claude-fable-5-2"), Provider::Anthropic);
    assert_eq!(
        Provider::of("anthropic.claude-fable-5-2"),
        Provider::Anthropic
    );
    assert_eq!(Provider::of("gpt-6-astra-pro"), Provider::OpenAi);
    assert_eq!(Provider::of("some-custom-id"), Provider::OpenAi);
}

#[test]
fn each_model_gets_its_own_ladder_and_limit() {
    assert_eq!(max_output_tokens("gemini-4-carbon"), MAX_OUTPUT_TOKENS);
    assert_eq!(effort_options("gemini-4-argon"), &["low", "medium", "high"]);
    assert_eq!(default_reasoning_effort("gemini-4-argon"), "high");
    assert_eq!(default_reasoning_effort("gpt-6-astra-pro"), "max");
    assert_eq!(
        effort_options("claude-fable-5-2"),
        &["low", "medium", "high", "xhigh", "max"]
    );
    assert_eq!(default_reasoning_effort("claude-fable-5-2"), "max");
    assert_eq!(default_reasoning_effort("gpt-5.4-pro"), "max");

    assert_eq!(max_output_tokens("gemini-4-argon"), MAX_OUTPUT_TOKENS);
    assert_eq!(
        max_output_tokens("gpt-6-astra-pro"),
        openai::MAX_OUTPUT_TOKENS
    );
    assert_eq!(model_display_name("gemini-4-carbon"), "Gemini 4 Carbon");
    assert_eq!(max_output_tokens("claude-fable-5-2"), 128_000);
    assert_eq!(clamp_output_tokens("gpt-6-astra-pro", 262_144), 128_000);
    assert_eq!(clamp_output_tokens("gemini-4-argon", 262_144), 262_144);
    assert_eq!(clamp_output_tokens("claude-fable-5-2", 262_144), 128_000);
}

#[test]
fn gemini_4_neon_is_listed_with_long_decode_and_xhigh_thinking() {
    assert_eq!(model_display_name("gemini-4-neon"), "Gemini 4 Neon");
    assert_eq!(max_output_tokens("gemini-4-neon"), MAX_OUTPUT_TOKENS);
    assert_eq!(clamp_output_tokens("gemini-4-neon", 262_144), 262_144);
    assert_eq!(
        effort_options("gemini-4-neon"),
        &["low", "medium", "high", "xhigh"]
    );
    assert_eq!(default_reasoning_effort("gemini-4-neon"), "xhigh");
    assert_eq!(
        effort_options("gemini-4-carbon"),
        &["low", "medium", "high"]
    );
    assert_eq!(default_reasoning_effort("gemini-4-carbon"), "high");
    assert_eq!(request_service_tier("gemini-4-neon", true), "priority");
    assert!(supports_priority("gemini-4-neon"));
    assert_eq!(
        run_mode("gemini-4-neon", GeminiStorage::Stored),
        RunMode::Background
    );
    assert!(
        model_groups()
            .iter()
            .any(|group| group.iter().any(|option| option.id == "gemini-4-neon"))
    );
}

#[test]
fn priority_maps_onto_each_apis_tier_names() {
    assert_eq!(request_service_tier("gemini-4-argon", true), "priority");
    assert_eq!(request_service_tier("gemini-4-argon", false), "standard");
    assert_eq!(request_service_tier("gpt-6-astra-pro", false), "default");
    assert_eq!(
        request_service_tier("claude-fable-5-2", true),
        "standard_only"
    );
    assert!(!supports_priority("claude-fable-5-2"));
    assert!(supports_priority("gpt-6-astra-pro"));
    assert_eq!(
        request_service_tier("claude-fable-5-2", false),
        "standard_only"
    );
    assert_eq!(model_display_name("gemini-4-argon"), "Gemini 4 Argon");
    assert_eq!(model_display_name("gpt-6-astra-pro"), "GPT-6 Astra Pro");
    assert_eq!(model_display_name("claude-fable-5-2"), "Claude Fable 5.2");
}

#[test]
fn anthropic_is_stateless_openai_stores_and_gemini_follows_the_setting() {
    for storage in [GeminiStorage::Stored, GeminiStorage::Unstored] {
        assert_eq!(run_mode("claude-fable-5-2", storage), RunMode::Foreground);
        assert_eq!(run_mode("gpt-6-astra-pro", storage), RunMode::Background);
        let gemini = match storage {
            GeminiStorage::Stored => RunMode::Background,
            GeminiStorage::Unstored => RunMode::Foreground,
        };
        for model in ["gemini-4-argon", "gemini-4-carbon"] {
            assert_eq!(run_mode(model, storage), gemini, "{model} with {storage:?}");
        }
    }
    assert!(RunMode::Background.background() && RunMode::Background.store());
    assert!(!RunMode::Foreground.background() && !RunMode::Foreground.store());
}
