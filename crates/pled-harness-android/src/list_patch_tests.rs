use super::*;

fn sig(rows: &[(u64, u64)]) -> Vec<(RowKey, u64)> {
    rows.iter()
        .map(|&(seq, rev)| (RowKey::Item(seq), rev))
        .collect()
}

#[test]
fn nothing_changed() {
    assert_eq!(diff(&sig(&[(1, 1)]), &sig(&[(1, 1)])), Patch::Noop);
    assert_eq!(diff(&[], &[]), Patch::Noop);
}

#[test]
fn the_first_rows_and_an_emptied_list_reset() {
    assert_eq!(diff(&[], &sig(&[(1, 1), (2, 1)])), Patch::Reset(2));
    assert_eq!(diff(&sig(&[(1, 1)]), &[]), Patch::Reset(0));
}

#[test]
fn a_growing_last_row_is_remeasured() {
    assert_eq!(
        diff(&sig(&[(1, 1), (2, 1)]), &sig(&[(1, 1), (2, 2)])),
        Patch::Remeasure(1..2)
    );
}

#[test]
fn an_appended_row_is_a_splice_at_the_end() {
    assert_eq!(
        diff(&sig(&[(1, 1)]), &sig(&[(1, 1), (2, 1)])),
        Patch::Splice {
            old: 1..1,
            new_count: 1
        }
    );
}

#[test]
fn a_row_that_changed_and_a_row_that_came_splice_together() {
    assert_eq!(
        diff(&sig(&[(1, 1), (2, 1)]), &sig(&[(1, 1), (2, 2), (3, 1)])),
        Patch::Splice {
            old: 1..2,
            new_count: 2
        }
    );
}

#[test]
fn a_removed_middle_row_leaves_its_neighbours() {
    assert_eq!(
        diff(&sig(&[(1, 1), (2, 1), (3, 1)]), &sig(&[(1, 1), (3, 1)])),
        Patch::Splice {
            old: 1..2,
            new_count: 0
        }
    );
}

#[test]
fn the_working_row_swapping_for_a_card_is_a_splice() {
    let old = vec![(RowKey::Item(1), 1), (RowKey::Working, 0)];
    let new = vec![
        (RowKey::Item(1), 1),
        (
            RowKey::Permission(pled_harness_types::PermissionId::new("p")),
            0,
        ),
    ];
    assert_eq!(
        diff(&old, &new),
        Patch::Splice {
            old: 1..2,
            new_count: 1
        }
    );
}
