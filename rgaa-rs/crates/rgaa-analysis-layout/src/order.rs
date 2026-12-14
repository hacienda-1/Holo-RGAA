//! Visual vs DOM reading order (10.3 and 5.3, spec §3).
//!
//! Nodes are grouped into lines with an 8 px tolerance, then sorted by `x`
//! (reversed for `dir=rtl`). Kendall's tau compares that visual sequence with
//! the DOM sequence; a positioned element jumping more than three ranks is
//! reported separately even when tau stays high.

use crate::snapshot::Node;
use rgaa_analysis::{analysis_error, Result};

/// Vertical tolerance for considering two boxes on the same line (spec §3).
pub const LINE_TOLERANCE_PX: f64 = 8.0;
/// A positioned element skipping more than this many ranks is a suspect.
pub const MAX_RANK_JUMP: usize = 3;

fn box_of(node: &Node) -> Option<rgaa_analysis::Rect> {
    node.bbox.filter(|_| node.is_visible() && node.has_text())
}

/// Indices of the nodes that take part in a reading order, in DOM order.
#[must_use]
pub fn ordered_indices(nodes: &[Node]) -> Vec<usize> {
    nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| box_of(node).map(|_| index))
        .collect()
}

/// Same set of indices, sorted by visual line (`y`) then horizontal position
/// (`x`), i.e. the order a sighted reader follows.
#[must_use]
pub fn visual_order(nodes: &[Node], rtl: bool) -> Vec<usize> {
    let mut sorted = ordered_indices(nodes);
    sorted.sort_by(|&left, &right| {
        let a = nodes[left].bbox.expect("filtered node has a box");
        let b = nodes[right].bbox.expect("filtered node has a box");
        a.y.partial_cmp(&b.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut line_y: Option<f64> = None;
    for index in sorted {
        let y = nodes[index].bbox.expect("box").y;
        match line_y {
            Some(current) if (y - current).abs() <= LINE_TOLERANCE_PX => {
                lines
                    .last_mut()
                    .expect("a line exists when line_y is set")
                    .push(index);
            }
            _ => {
                lines.push(vec![index]);
                line_y = Some(y);
            }
        }
    }

    let mut visual = Vec::with_capacity(lines.iter().map(Vec::len).sum());
    for mut line in lines {
        line.sort_by(|&left, &right| {
            let a = nodes[left].bbox.expect("box");
            let b = nodes[right].bbox.expect("box");
            a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)
        });
        if rtl {
            line.reverse();
        }
        visual.extend(line);
    }
    visual
}

/// Kendall's tau between two sequences of the same indices, plus the number
/// of discordant pairs (the "inversions" of the spec). Ties in the visual
/// sequence are handled with the tau-b denominator.
///
/// # Errors
///
/// Returns a layout error unless both sequences contain the same indices with
/// the same multiplicities.
pub fn kendall_tau(dom: &[usize], visual: &[usize]) -> Result<(f64, usize)> {
    let n = dom.len();
    let incompatible = || analysis_error("layout", "ordres DOM et visuel incompatibles");
    if n != visual.len() {
        return Err(incompatible());
    }
    let mut dom_indices = dom.to_vec();
    let mut visual_indices = visual.to_vec();
    dom_indices.sort_unstable();
    visual_indices.sort_unstable();
    if dom_indices != visual_indices {
        return Err(incompatible());
    }
    if n < 2 {
        return Ok((1.0, 0));
    }
    let mut ranks = visual[..n].to_vec();
    let mut scratch = vec![0; n];
    let discordant = sort_and_count(&mut ranks, &mut scratch);
    let mut visual_ties = 0;
    let mut run = 0;
    for pair in ranks.windows(2) {
        run = if pair[0] == pair[1] { run + 1 } else { 0 };
        visual_ties += run;
    }
    let pairs = n * (n - 1) / 2;
    let concordant = pairs - visual_ties - discordant;
    let denominator = (pairs - visual_ties) as f64;
    let tau = if denominator == 0.0 {
        1.0
    } else {
        (concordant as f64 - discordant as f64) / denominator
    };
    Ok((tau, discordant))
}

// While merging sorted halves, a right-hand rank smaller than the current
// left-hand rank is inverted with every remaining rank in the left half.
fn sort_and_count(ranks: &mut [usize], scratch: &mut [usize]) -> usize {
    if ranks.len() < 2 {
        return 0;
    }
    let (left, right) = ranks.split_at_mut(ranks.len() / 2);
    let (left_scratch, right_scratch) = scratch.split_at_mut(left.len());
    let mut inversions = sort_and_count(left, left_scratch) + sort_and_count(right, right_scratch);
    let (mut i, mut j) = (0, 0);
    for rank in scratch.iter_mut() {
        if i < left.len() && (j == right.len() || left[i] <= right[j]) {
            *rank = left[i];
            i += 1;
        } else {
            *rank = right[j];
            j += 1;
            inversions += left.len() - i;
        }
    }
    ranks.copy_from_slice(scratch);
    inversions
}

/// Index visual ranks once for constant-time lookup by DOM node index.
pub(crate) fn visual_ranks(node_count: usize, visual: &[usize]) -> Vec<Option<usize>> {
    let mut ranks = vec![None; node_count];
    for (rank, &index) in visual.iter().enumerate() {
        ranks[index] = Some(rank);
    }
    ranks
}

/// Whether a node's placement can move it across reading lines.
#[must_use]
pub fn is_positioned(node: &Node) -> Option<&str> {
    if node.order.is_some() {
        Some("order")
    } else if node.grid_area.is_some() {
        Some("grid-area")
    } else if matches!(node.position.as_deref(), Some("absolute") | Some("fixed")) {
        Some("position")
    } else {
        None
    }
}

/// 10.3 measurement: DOM order versus visual order (Kendall tau) and large
/// jumps caused by positioning.
///
/// # Errors
///
/// Returns a layout error if the DOM and visual orders contain different nodes.
pub fn reading_measurement(
    snapshot: &crate::snapshot::Snapshot,
    rtl: bool,
) -> Result<crate::mesures::Measurement> {
    use crate::mesures::{Measurement, Mesures, SautPositionne};
    use rgaa_analysis::Portee;

    let dom = ordered_indices(&snapshot.nodes);
    let visual = visual_order(&snapshot.nodes, rtl);
    let (tau, inversions) = kendall_tau(&dom, &visual)?;
    let ranks = visual_ranks(snapshot.nodes.len(), &visual);

    let sauts_positionnes = dom
        .iter()
        .enumerate()
        .filter_map(|(rang_dom, &index)| {
            let node = &snapshot.nodes[index];
            let motif = is_positioned(node)?;
            let rang_visuel = ranks[index]?;
            (rang_dom.abs_diff(rang_visuel) > MAX_RANK_JUMP).then(|| SautPositionne {
                selecteur: node.selecteur.clone(),
                rang_dom,
                rang_visuel,
                motif: motif.to_owned(),
            })
        })
        .collect::<Vec<_>>();

    let selecteur_of = |index: &usize| {
        snapshot
            .nodes
            .get(*index)
            .map_or_else(String::new, |node| node.selecteur.clone())
    };
    let mesure = Measurement::new(
        Mesures::ReadingOrder {
            tau,
            inversions,
            ordre_dom: dom.iter().map(selecteur_of).collect(),
            ordre_visuel: visual.iter().map(selecteur_of).collect(),
            sauts_positionnes: sauts_positionnes.clone(),
            direction: if rtl { "rtl" } else { "ltr" }.to_owned(),
            avis_modele: None,
        },
        Portee::Mesuree,
        &["10.3.1"],
    );
    if tau < 0.8 || !sauts_positionnes.is_empty() {
        Ok(mesure.suspect("ordre de lecture visuel et DOM divergents"))
    } else {
        Ok(mesure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(boxes: &[(f64, f64)]) -> Vec<Node> {
        boxes
            .iter()
            .enumerate()
            .map(|(index, (x, y))| Node {
                selecteur: format!("n{index}"),
                text: format!("texte {index}"),
                bbox: Some(rgaa_analysis::Rect {
                    x: *x,
                    y: *y,
                    width: 10.0,
                    height: 10.0,
                }),
                ..Node::default()
            })
            .collect()
    }

    #[test]
    fn lines_are_grouped_with_an_eight_pixel_tolerance() {
        let nodes = nodes(&[(100.0, 0.0), (0.0, 4.0), (50.0, 40.0)]);
        assert_eq!(visual_order(&nodes, false), vec![1, 0, 2]);
    }

    #[test]
    fn rtl_reverses_the_horizontal_reading_order() {
        let nodes = nodes(&[(0.0, 0.0), (100.0, 0.0)]);
        assert_eq!(visual_order(&nodes, true), vec![1, 0]);
    }

    #[test]
    fn kendall_tau_accounts_for_ties_separately_from_inversions() {
        let (tau, inversions) = kendall_tau(&[0, 1, 1, 2], &[1, 0, 1, 2])
            .expect("matching multisets");
        // Four concordant pairs, one discordant pair and one tie in each order.
        assert!((tau - 0.6).abs() < 1e-9, "{tau}");
        assert_eq!(inversions, 1);
    }

    #[test]
    fn kendall_tau_is_minus_one_for_a_full_reversal() {
        let (tau, inversions) = kendall_tau(&[0, 1, 2], &[2, 1, 0]).expect("matching orders");
        assert!((tau + 1.0).abs() < 1e-9, "{tau}");
        assert_eq!(inversions, 3);
    }

    #[test]
    fn kendall_tau_rejects_incompatible_orders() {
        assert!(kendall_tau(&[0, 1], &[0]).is_err());
        assert!(kendall_tau(&[0], &[1]).is_err());
        assert!(kendall_tau(&[0, 0, 1], &[0, 1, 1]).is_err());
    }
}
