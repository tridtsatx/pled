//! Settings › Providers: ordering of the cards and their grouping by vendor. Pure logic; the
//! rendering is in `settings_providers`.

use pled_harness_types::{AuthState, brand};

use super::settings_logic::ProviderRowAction;

/// A signed-in provider, or an external CLI that is ready: counts toward "connected".
/// Local endpoints report `Configured` unconditionally and never count.
pub(super) fn is_connected(action: ProviderRowAction, state: &AuthState) -> bool {
    matches!(
        (action, state),
        (ProviderRowAction::SignedIn, _) | (ProviderRowAction::ExternalCli, AuthState::Configured)
    )
}

/// Sort rank of a card: connected first, then needs-attention, then the rest.
pub(super) fn row_rank(action: ProviderRowAction, state: &AuthState) -> u8 {
    match (action, state) {
        (ProviderRowAction::SignedIn, _) => 0,
        (ProviderRowAction::ExternalCli, AuthState::Configured) => 1,
        (ProviderRowAction::ExternalCli, AuthState::NeedsAttention { .. }) => 2,
        (ProviderRowAction::SignedOut, AuthState::NeedsAttention { .. }) => 3,
        (ProviderRowAction::ExternalCli, AuthState::NotConfigured) => 4,
        (ProviderRowAction::SignedOut, AuthState::Configured | AuthState::NotConfigured) => 5,
        (ProviderRowAction::LocalNoSignIn, _) => 6,
    }
}

/// The vendor a provider belongs to: its brand (by id, then endpoint host) folded into the
/// vendor that owns it, else itself.
pub(super) fn vendor_key(id: &str, base_url: Option<&str>) -> String {
    brand::icon_key(id, base_url).map_or_else(
        || id.trim().to_ascii_lowercase(),
        |key| brand::vendor_of(key).to_owned(),
    )
}

/// The entries of one vendor, in their incoming order.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct VendorGroup<T> {
    pub key: String,
    pub items: Vec<T>,
    pub connected: usize,
}

/// Groups `rows` (already ordered by [`row_rank`]) by vendor. Groups come in the order of their
/// first row, so the one holding the best-ranked entry leads; rows keep their order inside.
pub(super) fn group_by_vendor<T>(
    rows: Vec<T>,
    vendor: impl Fn(&T) -> String,
    connected: impl Fn(&T) -> bool,
) -> Vec<VendorGroup<T>> {
    let mut groups: Vec<VendorGroup<T>> = Vec::new();
    for row in rows {
        let key = vendor(&row);
        let is_connected = connected(&row);
        match groups.iter_mut().find(|g| g.key == key) {
            Some(group) => {
                group.connected += usize::from(is_connected);
                group.items.push(row);
            }
            None => groups.push(VendorGroup {
                key,
                connected: usize::from(is_connected),
                items: vec![row],
            }),
        }
    }
    groups
}

/// Whether a group shows its entries. Collapsed by default unless something in it is connected;
/// `toggled` (the user clicked the header) flips that. `forced` (an editor is open in it, or a
/// search jump targets it) always opens it.
pub(super) fn group_open(connected: usize, toggled: bool, forced: bool) -> bool {
    forced || ((connected > 0) != toggled)
}
