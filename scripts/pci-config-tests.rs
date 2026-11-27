#[path = "../shared/pci_config_access.rs"]
mod access;
#[path = "../shared/pci_config_probe.rs"]
mod probe;

#[unsafe(no_mangle)]
pub unsafe fn pci_read_byte_probe(base: usize, offset: usize) -> Option<u8> {
    access::read8(base, 4096, offset)
}
#[unsafe(no_mangle)]
pub unsafe fn pci_read_word_probe(base: usize, offset: usize) -> Option<u16> {
    access::read16(base, 4096, offset)
}

#[unsafe(no_mangle)]
pub unsafe fn pci_read_probe(base: usize, offset: usize) -> Option<u32> {
    access::read32(base, 4096, offset)
}
#[unsafe(no_mangle)]
pub unsafe fn pci_write_probe(base: usize, offset: usize, value: u32) -> Option<()> {
    access::write32(base, 4096, offset, value)
}
#[unsafe(no_mangle)]
pub unsafe fn pci_word_probe(base: usize, offset: usize, value: u16) -> Option<()> {
    access::write16(base, 4096, offset, value)
}
#[test]
fn widths_preserve_adjacent_bytes_and_reject_bad_ranges() {
    let mut memory = [0xa5a5a5a5u32; 1024];
    let base = memory.as_mut_ptr() as usize;
    unsafe {
        assert_eq!(access::write32(base, 4096, 0x100, 0x14d81022), Some(()));
        assert_eq!(access::read32(base, 4096, 0x100), Some(0x14d81022));
        assert_eq!(access::read16(base, 4096, 0x100), Some(0x1022));
        assert_eq!(access::read16(base, 4096, 0x102), Some(0x14d8));
        assert_eq!(access::read8(base, 4096, 0x101), Some(0x10));
        assert_eq!(access::read16(base, 4096, 1), None);
        assert_eq!(access::read16(base, 4096, 4095), None);
        assert_eq!(access::read8(base, 4096, 4095), Some(0xa5));
        assert_eq!(access::read8(base, 4096, 4096), None);
        assert_eq!(access::read16(usize::MAX - 1, 4096, 2), None);
        assert_eq!(access::read8(usize::MAX, 4096, 1), None);
        assert_eq!(access::write16(base, 4096, 0x102, 0x1234), Some(()));
        assert_eq!(access::read32(base, 4096, 0x100), Some(0x12341022));
        assert_eq!(memory[0x100 / 4 - 1], 0xa5a5a5a5);
        assert_eq!(memory[0x100 / 4 + 1], 0xa5a5a5a5);
        assert_eq!(access::write16(base, 4096, 4094, 0xbeef), Some(()));
        assert_eq!(access::read32(base, 4096, 4092), Some(0xbeefa5a5));
        for offset in [1, 4094, 4096, usize::MAX] {
            assert_eq!(access::read32(base, 4096, offset), None);
            assert_eq!(access::write32(base, 4096, offset, 0), None);
        }
        for offset in [1, 4095, 4096, usize::MAX] {
            assert_eq!(access::write16(base, 4096, offset, 0), None);
        }
        assert_eq!(access::read32(usize::MAX - 1, 4096, 4), None);
        assert_eq!(access::read32(base, 3, 0), None);
    }
}

#[test]
fn capture_reassembles_actual_widths_and_preserves_failures() {
    let mut r = probe::Record::new(0xe0000000);
    let mut counts = [0; 3];
    r.capture(0, |offset, width| {
        counts[width.trailing_zeros() as usize] += 1;
        let value = 0x14d81022u32 >> ((offset & 3) * 8);
        Ok(if width == 4 {
            value
        } else {
            value & ((1 << (width * 8)) - 1)
        })
    });
    assert_eq!(counts, [64, 32, 16]);
    assert!(r.validate());
    for s in &r.samples[..48] {
        assert_eq!((s.value, s.valid, s.status), (0x14d81022, 1, 0));
    }
    assert!(r.differences().0);
    r.capture(1, |offset, _| {
        if offset & 3 == 1 {
            Err(0x8000000000000003)
        } else {
            Ok(0)
        }
    });
    let s = r.samples[probe::Record::index(1, 0, 0, 0)];
    assert_eq!(
        (s.value, s.valid, s.failed_part, s.status),
        (0, 0, 1, 0x8000000000000003)
    );
    assert!(r.validate());
}

#[test]
fn comparison_flags_are_independent_and_incomplete_never_matches() {
    let mut r = probe::Record::new(0xe0000000);
    for stage in 0..3 {
        r.capture(stage, |_, _| Ok(0));
    }
    assert!(r.validate());
    assert_eq!(r.differences(), (false, false, false, false, false));
    r.samples[probe::Record::index(1, 1, 4, 0)].value = 1;
    assert_eq!(r.differences(), (false, true, true, true, true));
    r.samples[probe::Record::index(1, 1, 4, 0)] = probe::Sample::MISSING;
    assert_eq!(r.differences(), (true, false, false, false, false));
    assert!(r.validate());
    let mut bad = r;
    bad.samples[0].valid = 2;
    assert!(!bad.validate());
    bad = r;
    bad.version = 2;
    assert!(!bad.validate());
    bad = r;
    bad.ecam += 1;
    assert!(!bad.validate());
    bad = r;
    bad.reserved = 1;
    assert!(!bad.validate());
    bad = r;
    bad.samples[0].status = 1;
    assert!(!bad.validate());
    assert!(probe::Record::NONE.validate());
    bad = probe::Record::NONE;
    bad.ecam = 4096;
    assert!(!bad.validate());
}

#[test]
fn unavailable_dword_does_not_hide_byte_word_disagreement() {
    let mut r = probe::Record::new(0xe0000000);
    r.capture(0, |_, width| match width {
        1 => Ok(0x11),
        2 => Ok(0x2222),
        _ => Err(3),
    });
    assert!(r.validate());
    assert_eq!(r.differences(), (true, true, false, false, false));
    r.samples[probe::Record::index(0, 0, 0, 2)].failed_part = 1;
    assert!(!r.validate());
}
