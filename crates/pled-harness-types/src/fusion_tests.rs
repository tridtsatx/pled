use super::*;
use crate::ids::SessionId;
use crate::protocol::Request;
use crate::state::SessionMeta;

fn pick() -> FusionPick {
    FusionPick {
        lead: ModelRoute::new("devin", "claude-opus-5"),
        sidekick: ModelRoute::new("devin", "swe-2"),
    }
}

#[test]
fn only_the_virtual_entry_is_a_fusion_route() {
    assert!(is_fusion_route(&ModelRoute::new("devin", FUSION_MODEL_ID)));
    assert!(!is_fusion_route(&ModelRoute::new("devin", "swe-2")));
    assert!(!is_fusion_route(&ModelRoute::new("devin", "fusion-opus")));
}

#[test]
fn label_drops_the_shared_provider() {
    assert_eq!(pick().short_label(), "claude-opus-5 · swe-2");
    let mixed = FusionPick {
        sidekick: ModelRoute::new("other", "m"),
        ..pick()
    };
    assert_eq!(mixed.short_label(), "devin/claude-opus-5 · other/m");
}

#[test]
fn session_meta_carries_the_pair_and_older_rows_load_without_it() {
    let mut meta = SessionMeta::new(
        SessionId::new("ses_1"),
        "/p".into(),
        ModelRoute::new("devin", "claude-opus-5"),
    );
    meta.fusion = Some(pick());
    let json = serde_json::to_string(&meta).unwrap();
    let back: SessionMeta = serde_json::from_str(&json).unwrap();
    assert_eq!(back.fusion, Some(pick()));

    // A session written before Fusion existed has no such key.
    meta.fusion = None;
    let json = serde_json::to_string(&meta).unwrap();
    assert!(!json.contains("fusion"), "{json}");
    let back: SessionMeta = serde_json::from_str(&json).unwrap();
    assert_eq!(back.fusion, None);
}

#[test]
fn set_fusion_round_trips_and_is_bounded() {
    let request = Request::SetFusion {
        fusion: Some(FusionChoice {
            provider: Some("devin".into()),
            lead: Some(pick().lead),
            sidekick: None,
        }),
    };
    let json = serde_json::to_string(&request).unwrap();
    assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), request);
    assert!(request.validate().is_ok());
    assert!(Request::SetFusion { fusion: None }.validate().is_ok());

    let oversized = Request::SetFusion {
        fusion: Some(FusionChoice {
            provider: None,
            lead: Some(ModelRoute::new("devin", "m".repeat(10_000))),
            sidekick: None,
        }),
    };
    assert!(oversized.validate().is_err());
}
