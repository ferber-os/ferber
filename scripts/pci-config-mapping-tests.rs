#[path = "../shared/pci_config_mapping.rs"]
mod mapping;
use std::collections::BTreeMap;

const PHYSICAL: u64 = 0xf000_0000;
const PAT: u64 = 0x0606_0606_0006_0606;

fn tables(leaf_shift: u32) -> BTreeMap<u64, u64> {
    let mut entries = BTreeMap::new();
    let mut frame = 0x1000;
    for shift in [39, 30, 21, 12] {
        let at = frame + ((PHYSICAL >> shift) & 511) * 8;
        if shift == leaf_shift {
            let base = PHYSICAL & !((1 << shift) - 1);
            entries.insert(at, base | 1 | 0x18 | if shift == 12 { 0 } else { 0x80 });
            break;
        }
        entries.insert(at, (frame + 4096) | 1);
        frame += 4096;
    }
    entries
}
fn verify(entries: &BTreeMap<u64, u64>) -> Result<(), mapping::Error> {
    mapping::identity_uc(PHYSICAL, 0x1000, 0, PAT, 48, true, true, |at| {
        entries.get(&at).copied()
    })
}

#[test]
fn supported_leaf_sizes_resolve_identity_with_uc_pat() {
    for shift in [12, 21, 30] {
        assert_eq!(verify(&tables(shift)), Ok(()));
    }
}

#[test]
fn large_and_small_leaf_pat_bits_are_distinct() {
    for shift in [12, 21, 30] {
        let mut entries = tables(shift);
        let leaf = *entries.keys().last().unwrap();
        *entries.get_mut(&leaf).unwrap() |= 1 << if shift == 12 { 7 } else { 12 };
        let pat = 0x0006_0606_0606_0606;
        assert!(
            mapping::identity_uc(PHYSICAL, 0x1000, 0, pat, 48, true, true, |at| entries
                .get(&at)
                .copied())
            .is_ok()
        );
        assert!(verify(&entries).is_err());
    }
}

#[test]
fn non_uc_missing_wrong_and_reserved_mappings_are_rejected() {
    let entries = tables(12);
    assert!(
        mapping::identity_uc(PHYSICAL, 0x1000, 0, u64::MAX, 48, true, true, |at| entries
            .get(&at)
            .copied())
        .is_err()
    );
    assert!(mapping::identity_uc(PHYSICAL, 0x1000, 0, PAT, 48, true, true, |_| None).is_err());
    let leaf = *entries.keys().last().unwrap();
    for invalid in [0, 0xe000_0000 | 0x19, PHYSICAL | 0x19 | (1 << 52)] {
        let mut modified = entries.clone();
        modified.insert(leaf, invalid);
        assert!(verify(&modified).is_err());
    }
    let mut modified = tables(30);
    *modified.values_mut().last().unwrap() |= 1 << 13;
    assert!(verify(&modified).is_err());
    let mut modified = entries.clone();
    *modified.values_mut().next().unwrap() |= 1 << 7;
    assert!(verify(&modified).is_err());
}

#[test]
fn unsupported_modes_and_invalid_inputs_do_not_read_tables() {
    for (physical, cr3, cr4, bits) in [
        (PHYSICAL, 0x1000, 1 << 12, 48),
        (PHYSICAL, 0x1001, 0, 48),
        (PHYSICAL, (1 << 49) | 0x1000, 0, 48),
        (PHYSICAL, 0x1000, 0, 31),
        (PHYSICAL, 0x1000, 0, 53),
        (0, 0x1000, 0, 48),
        (PHYSICAL + 1, 0x1000, 0, 48),
        (1 << 47, 0x1000, 0, 48),
        (u64::MAX - 4095, 0x1000, 0, 48),
    ] {
        assert!(
            mapping::identity_uc(physical, cr3, cr4, PAT, bits, true, true, |_| panic!(
                "invalid input reached page-table reader"
            ))
            .is_err()
        );
    }
}

#[test]
fn pcid_nx_and_one_gib_support_are_checked() {
    let entries = tables(12);
    assert!(
        mapping::identity_uc(PHYSICAL, 0x1001, 1 << 17, PAT, 48, true, true, |at| entries
            .get(&at)
            .copied())
        .is_ok()
    );
    let mut nx = entries.clone();
    *nx.values_mut().next().unwrap() |= 1 << 63;
    assert!(
        mapping::identity_uc(PHYSICAL, 0x1000, 0, PAT, 48, false, true, |at| nx
            .get(&at)
            .copied())
        .is_err()
    );
    assert!(verify(&nx).is_ok());
    let huge = tables(30);
    assert!(
        mapping::identity_uc(PHYSICAL, 0x1000, 0, PAT, 48, true, false, |at| huge
            .get(&at)
            .copied())
        .is_err()
    );
}

#[test]
fn user_accessible_and_out_of_width_table_frames_are_rejected() {
    let mut entries = tables(12);
    for value in entries.values_mut() {
        *value |= 4;
    }
    assert!(verify(&entries).is_err());
    let mut entries = tables(12);
    *entries.values_mut().next().unwrap() |= 1 << 49;
    assert!(verify(&entries).is_err());
    let mut entries = tables(12);
    *entries.values_mut().next().unwrap() = 1;
    assert!(verify(&entries).is_err());
}
