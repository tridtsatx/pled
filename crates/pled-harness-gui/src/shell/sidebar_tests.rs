use pled_harness_app::state::Connection;

use super::connection_label;

#[test]
fn a_remote_window_names_its_host_in_every_link_state() {
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), None),
        "1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Connected, Some("1.2.0"), Some("vps")),
        "remote vps · 1.2.0"
    );
    assert_eq!(
        connection_label(&Connection::Reconnecting { attempt: 3 }, None, Some("vps")),
        "remote vps · reconnecting #3"
    );
    assert_eq!(
        connection_label(
            &Connection::Disconnected {
                reason: "relay down".to_owned()
            },
            None,
            Some("vps")
        ),
        "remote vps · disconnected"
    );
}
