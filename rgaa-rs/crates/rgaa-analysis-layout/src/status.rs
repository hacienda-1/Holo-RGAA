//! 7.5 — status messages appearing after an action, and their AX exposure.

use crate::mesures::{bounded, Measurement, MessageStatut, Mesures};
use crate::snapshot::Snapshot;
use rgaa_analysis::Portee;
use std::collections::HashSet;

// Per proof, independent of the configured action limit. This also bounds
// proof conversion: JSON adds fixed overhead per message and at most six
// bytes per input byte for string escaping.
const MAX_MESSAGES: usize = 1024;
const MAX_MESSAGE_BYTES: usize = 256 * 1024;

/// 7.5 measurement. A visible message must sit in an `aria-live` region, carry
/// `role=status|alert`, or receive focus; otherwise it is not restored to AT.
#[must_use]
pub fn analyze(snapshot: &Snapshot, max_actions: usize) -> Measurement {
    let allowed = bounded(0..snapshot.actions.len(), max_actions);
    let ax_by_node = snapshot.first_ax_by_node();
    let mut messages = Vec::new();
    let mut ignored = 0usize;
    let mut non_restitues = false;
    let mut remaining_bytes = MAX_MESSAGE_BYTES;
    let mut limited = false;

    'actions: for index in allowed {
        let action = &snapshot.actions[index];
        let Some(target) = snapshot.nodes.get(action.target) else {
            ignored += 1;
            continue;
        };
        if target.is_forbidden_action() {
            ignored += 1;
            continue;
        }
        // A node may be observed again after a different action (with different focus).
        let mut seen = HashSet::new();
        for &message_index in &action.produced {
            let Some(node) = snapshot.nodes.get(message_index) else {
                continue;
            };
            if !node.is_visible() || !seen.insert(message_index) || !node.has_text() {
                continue;
            }
            let ax = ax_by_node[message_index];
            if messages.len() == MAX_MESSAGES {
                limited = true;
                break 'actions;
            }
            let region_live = node
                .aria_live
                .as_deref()
                .or_else(|| ax.and_then(|ax| ax.live.as_deref()))
                .filter(|&value| value != "off");
            let role = node.role.as_deref().or_else(|| {
                ax.map(|ax| ax.role.as_str())
                    .filter(|role| matches!(*role, "status" | "alert"))
            });
            let bytes = node
                .selecteur
                .len()
                .saturating_add(node.text.len())
                .saturating_add(region_live.map_or(0, str::len))
                .saturating_add(role.map_or(0, str::len));
            let Some(next_remaining) = remaining_bytes.checked_sub(bytes) else {
                limited = true;
                break 'actions;
            };
            remaining_bytes = next_remaining;
            let focus = action.focus_after == Some(message_index)
                || ax.is_some_and(|ax| ax.has_state("focused"));
            let exposed =
                region_live.is_some() || matches!(role, Some("status") | Some("alert")) || focus;
            non_restitues |= !exposed;
            messages.push(MessageStatut {
                selecteur: node.selecteur.clone(),
                texte: node.text.clone(),
                region_live: region_live.map(str::to_owned),
                role: role.map(str::to_owned),
                focus,
            });
        }
    }

    let mesure = Measurement::new(
        Mesures::Status {
            messages,
            actions_ignorees: ignored,
        },
        if limited {
            Portee::Estimee
        } else {
            Portee::Mesuree
        },
        &["7.5.1", "7.5.2"],
    );
    match (limited, non_restitues) {
        (true, true) => mesure.suspect("message visible non restitué ; mesure limitée"),
        (true, false) => mesure.suspect("mesure limitée : budget de messages de statut dépassé"),
        (false, true) => mesure.suspect("message visible non restitué"),
        (false, false) => mesure,
    }
}
