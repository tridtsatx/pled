use pled_harness_app::app::reply::handle_reply;
use pled_harness_app::state::{CellKind, ClientState};
use pled_harness_types::{Config, FusionRefusal, ModelRoute, Reply, ToastLevel, TranscriptKind};

// A separate test process: changing the UI language must not race other app tests.
#[test]
fn fusion_refusals_use_the_receiving_clients_language_and_keep_route_details() {
    let mut state: ClientState = ClientState::new(Config::default(), "test".into());
    let reasons = [
        FusionRefusal::Zdr,
        FusionRefusal::UnsupportedProvider {
            provider: "other".into(),
        },
        FusionRefusal::NoLead {
            provider: "custom-devin".into(),
        },
        FusionRefusal::MixedProviders {
            route: ModelRoute::new("other", "model-1"),
            provider: "custom-devin".into(),
        },
        FusionRefusal::Recursive,
        FusionRefusal::Restricted {
            route: ModelRoute::new("devin", "restricted-1"),
        },
    ];
    for (lang, words) in [
        (
            "en",
            [
                "zero-data-retention",
                "other",
                "custom-devin",
                "other/model-1",
                "own",
                "restricted-1",
            ],
        ),
        (
            "ru",
            [
                "ZDR",
                "other",
                "custom-devin",
                "other/model-1",
                "саму",
                "restricted-1",
            ],
        ),
    ] {
        pled_harness_i18n::set_language(lang);
        for (reason, word) in reasons.iter().zip(words) {
            let reply = Reply::FusionRejected {
                reason: reason.clone(),
            };
            let bytes = serde_json::to_vec(&reply).unwrap();
            handle_reply(
                Ok(serde_json::from_slice(&bytes).unwrap()),
                &mut state,
                None,
                &mut (),
            );
            let CellKind::Item(TranscriptKind::Notice {
                level: ToastLevel::Error,
                text,
            }) = &state.transcript.cells.back().unwrap().kind
            else {
                panic!("expected error notice")
            };
            assert!(text.contains(word), "{text}");
            assert_eq!(
                text.chars().any(|c| ('а'..='я').contains(&c)),
                lang == "ru",
                "{text}"
            );
        }
    }
}
