//! Fixed read-only root-configuration observations, never activation authority.
#![allow(dead_code)]
pub const OFFSETS: [usize; 8] = [0, 8, 12, 44, 0x100, 0x108, 0x10c, 0x200];
pub const WIDTHS: [usize; 3] = [1, 2, 4];
pub const STAGES: usize = 3;
pub const SWEEPS: usize = 2;
pub const SAMPLES: usize = STAGES * SWEEPS * OFFSETS.len() * WIDTHS.len();
pub const UNAVAILABLE: u64 = u64::MAX;
const MAGIC: u64 = u64::from_le_bytes(*b"FRPCFG01");

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub status: u64,
    pub value: u32,
    pub valid: u8,
    pub failed_part: u8,
    pub reserved: u16,
}
impl Sample {
    pub const MISSING: Self = Self {
        status: UNAVAILABLE,
        value: 0,
        valid: 0,
        failed_part: 0,
        reserved: 0,
    };
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub magic: u64,
    pub version: u32,
    pub size: u32,
    pub ecam: u64,
    pub requester: u32,
    pub reserved: u32,
    pub samples: [Sample; SAMPLES],
}
impl Default for Record {
    fn default() -> Self {
        Self::NONE
    }
}
impl Record {
    pub const NONE: Self = Self {
        magic: 0,
        version: 0,
        size: 0,
        ecam: 0,
        requester: 0,
        reserved: 0,
        samples: [Sample {
            status: 0,
            value: 0,
            valid: 0,
            failed_part: 0,
            reserved: 0,
        }; SAMPLES],
    };
    pub const fn new(ecam: u64) -> Self {
        Self {
            magic: MAGIC,
            version: 1,
            size: core::mem::size_of::<Self>() as u32,
            ecam,
            requester: 0,
            reserved: 0,
            samples: [Sample::MISSING; SAMPLES],
        }
    }
    pub fn validate(&self) -> bool {
        if self.magic == 0 {
            return *self == Self::NONE;
        }
        self.magic == MAGIC
            && self.version == 1
            && self.size as usize == core::mem::size_of::<Self>()
            && self.ecam & 4095 == 0
            && self.requester == 0
            && self.reserved == 0
            && self.samples.iter().enumerate().all(|(i, s)| {
                s.reserved == 0
                    && (s.failed_part as usize) < 4 / WIDTHS[i % WIDTHS.len()]
                    && match s.valid {
                        0 => s.value == 0 && s.status != 0,
                        1 => s.status == 0 && s.failed_part == 0,
                        _ => false,
                    }
            })
    }
    pub fn present(&self) -> bool {
        self.magic == MAGIC
    }
    pub fn index(stage: usize, sweep: usize, offset: usize, width: usize) -> usize {
        ((stage * SWEEPS + sweep) * OFFSETS.len() + offset) * WIDTHS.len() + width
    }
    pub fn capture(
        &mut self,
        stage: usize,
        mut read: impl FnMut(usize, usize) -> Result<u32, u64>,
    ) {
        assert!(stage < STAGES);
        for sweep in 0..SWEEPS {
            for (at, offset) in OFFSETS.iter().enumerate() {
                for (wi, width) in WIDTHS.iter().copied().enumerate() {
                    let mut sample = Sample {
                        valid: 1,
                        ..Sample::default()
                    };
                    for part in 0..4 / width {
                        match read(offset + part * width, width) {
                            Ok(v) if width == 4 || v < (1 << (width * 8)) => {
                                sample.value |= v << (part * width * 8)
                            }
                            Ok(_) => {
                                sample = Sample {
                                    status: UNAVAILABLE,
                                    failed_part: part as u8,
                                    ..Sample::default()
                                };
                                break;
                            }
                            Err(status) => {
                                sample = Sample {
                                    status: if status == 0 { UNAVAILABLE } else { status },
                                    failed_part: part as u8,
                                    ..Sample::default()
                                };
                                break;
                            }
                        }
                    }
                    self.samples[Self::index(stage, sweep, at, wi)] = sample;
                }
            }
        }
    }
    /// Independent evidence flags; incomplete samples never compare as matching.
    pub fn differences(&self) -> (bool, bool, bool, bool, bool) {
        let mut flags = [false; 5]; // incomplete, width, path, stage, unstable
        for stage in 0..STAGES {
            for sweep in 0..SWEEPS {
                for at in 0..OFFSETS.len() {
                    for wi in 0..WIDTHS.len() {
                        let s = self.samples[Self::index(stage, sweep, at, wi)];
                        if s.valid != 1 {
                            flags[0] = true;
                            continue;
                        }
                        for other_width in 0..WIDTHS.len() {
                            let other = self.samples[Self::index(stage, sweep, at, other_width)];
                            if other.valid == 1 && other.value != s.value {
                                flags[1] = true;
                            }
                        }
                        for (flag, other) in [
                            (2, Self::index(0, sweep, at, wi)),
                            (3, Self::index(1, sweep, at, wi)),
                            (4, Self::index(stage, 0, at, wi)),
                        ] {
                            let o = self.samples[other];
                            if o.valid == 1
                                && o.value != s.value
                                && (flag != 2 || stage == 1)
                                && (flag != 3 || stage == 2)
                            {
                                flags[flag] = true;
                            }
                        }
                    }
                }
            }
        }
        (flags[0], flags[1], flags[2], flags[3], flags[4])
    }
}
const _: () = assert!(core::mem::size_of::<Sample>() == 16);
const _: () = assert!(core::mem::size_of::<Record>() == 2336);
