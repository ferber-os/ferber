//! AMD 48882 rev 3.11: DTE table 7, PTE tables 17/18, IRTE table 20,
//! commands sections 2.4.1–2.4.5. No ATS, PASID, guest mode or pass-through.
#![allow(dead_code)]
pub const PAGE: usize = 4096;
pub const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;
pub const DEVICE_COUNT: usize = 65536;
pub const DEVICE_TABLE_BYTES: usize = DEVICE_COUNT * 32;
pub const IOVA_LIMIT: usize = 1 << 30;
pub const IR: u64 = 1 << 61;
pub const IW: u64 = 1 << 62;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Busy,
    Fault,
    Timeout,
}
fn page(address: u64) -> Result<u64, Error> {
    if address == 0 || address & !ADDRESS_MASK != 0 {
        Err(Error::Invalid)
    } else {
        Ok(address)
    }
}
/// V=1, TV=0 terminates DMA translation (AMD 48882 table 8); IV=1
/// aborts interrupts. Avoid mode-zero IR/IW denial, which QEMU bypasses.
/// SMIs require the separate deny-all filter.
pub const DENY: [u64; 4] = [1, 0, 1, 0];
pub fn device_entry(root: u64, interrupt_table: u64, domain: u16) -> Result<[u64; 4], Error> {
    let root = page(root)?;
    let interrupt_table = page(interrupt_table)?;
    if domain == 0 {
        return Err(Error::Invalid);
    }
    // Mode=2 gives a 30-bit IOVA; IV=1, IntCtl=10b, IntTabLen=0
    // admits only index zero in the basic-format interrupt table.
    Ok([
        root | 3 | (2 << 9) | IR | IW,
        domain as u64,
        interrupt_table | 1 | (2 << 60),
        0,
    ])
}
pub fn directory(next: u64) -> Result<u64, Error> {
    Ok(page(next)? | 1 | (1 << 9) | IR | IW)
}
pub fn leaf(physical: u64, permissions: u64) -> Result<u64, Error> {
    let physical = page(physical)?;
    if permissions == 0 || permissions & !3 != 0 {
        return Err(Error::Invalid);
    }
    Ok(physical
        | 1
        | (1 << 60)
        | if permissions & 1 != 0 { IR } else { 0 }
        | if permissions & 2 != 0 { IW } else { 0 })
}
pub fn interrupt(vector: u8, apic: u8) -> Result<u32, Error> {
    if vector < 32 {
        return Err(Error::Invalid);
    }
    Ok(1 | ((apic as u32) << 8) | ((vector as u32) << 16))
}
pub fn device_table_base(physical: u64) -> Result<u64, Error> {
    Ok(page(physical)? | 0x1ff)
}
pub fn ring_base(physical: u64) -> Result<u64, Error> {
    Ok(page(physical)? | (8 << 56))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command(pub [u64; 2]);
impl Command {
    pub const fn invalidate_all() -> Self {
        Self([8 << 60, 0])
    }
    pub const fn invalidate_device(rid: u16) -> Self {
        Self([(2 << 60) | rid as u64, 0])
    }
    pub const fn invalidate_interrupt(rid: u16) -> Self {
        Self([(5 << 60) | rid as u64, 0])
    }
    pub const fn invalidate_domain(domain: u16) -> Self {
        // S=PDE=1, GN=0, address=7_FFFF_FFFF_FFFFh invalidates the entire domain.
        Self([(3 << 60) | ((domain as u64) << 32), 0x7fff_ffff_ffff_f003])
    }
    pub fn completion(physical: u64, sequence: u64) -> Result<Self, Error> {
        if physical == 0 || physical & 7 != 0 || physical >= 1 << 52 || sequence == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self([(1 << 60) | physical | 5, sequence]))
    }
}
pub const CONTROL: usize = 0x18;
pub const EXTENDED_FEATURES: usize = 0x30;
pub const IASUP: u64 = 1 << 6;
pub const BLK_STOP_MARK_SUP: u64 = 1 << 44;
pub const EPH_SUP: u64 = 1 << 50;
pub const BLK_STOP_MARK_EN: u64 = 1 << 41;
pub const EPH_EN: u64 = 1 << 45;
/// AMD 48882 rev 3.10, pp. 183, 212: preserve supported PPR handling
/// configuration without enabling PPR processing or its log.
pub const fn preserved_control_bits(control: u64, features: u64) -> u64 {
    control
        & (if features & BLK_STOP_MARK_SUP != 0 {
            BLK_STOP_MARK_EN
        } else {
            0
        } | if features & EPH_SUP != 0 { EPH_EN } else { 0 })
}
/// Existing activation policy, not a register's architectural writable-bit mask.
pub const fn rejected_control_bits(control: u64, features: u64) -> u64 {
    control & !((1 << 10) | preserved_control_bits(control, features))
}
pub const fn rejected_status_bits(status: u64) -> u64 {
    status & 0x18
}
pub const fn supports_invalidate_all(features: u64) -> bool {
    features & IASUP != 0
}
pub const fn supports_smi_filter(features: u64) -> bool {
    (features >> 16) & 3 == 1 && (features >> 18) & 7 <= 4
}

pub const COMPLETION_TIMEOUT_US: u64 = 1_000_000;
pub const STATUS: usize = 0x2020;
pub const COMMAND_HEAD: usize = 0x2000;
pub const COMMAND_TAIL: usize = 0x2008;
pub const EVENT_HEAD: usize = 0x2010;
pub const EVENT_TAIL: usize = 0x2018;
pub const ENABLE: u64 = 1 | (1 << 2) | (1 << 10) | (1 << 12) | (1 << 22) | (1 << 24);
#[cfg(any(test, feature = "qemu-dma-probe"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QemuDmaFault {
    pub requester: u16,
    pub address: u64,
    /// QEMU amdvi_page_fault encodes IOMMU_RO/WO in info bits 0/1.
    pub permissions: u8,
}
/// Coherent memory identifiers are private to a trusted owner. Implementations
/// retain all buffers while enabled, including on failed completion/quiescence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buffer {
    Devices,
    Commands,
    Events,
    Completion,
    Root,
    Leaves,
    Interrupts,
}
pub trait Hardware {
    type Deadline;
    fn deadline(&self, microseconds: u64) -> Result<Self::Deadline, Error>;
    fn expired(&self, deadline: &mut Self::Deadline) -> Result<bool, Error>;
    fn read_register(&self, offset: usize) -> Result<u64, Error>;
    fn write_register(&mut self, offset: usize, value: u64) -> Result<(), Error>;
    fn physical(&self, buffer: Buffer) -> u64;
    fn read(&self, buffer: Buffer, offset: usize) -> Result<u64, Error>;
    fn write(&mut self, buffer: Buffer, offset: usize, value: u64) -> Result<(), Error>;
    fn fence(&self);
}
pub struct Engine<H: Hardware> {
    hardware: H,
    tail: usize,
    sequence: u64,
    poisoned: bool,
    enabled: bool,
}
impl<H: Hardware> Engine<H> {
    pub fn new(hardware: H) -> Self {
        Self {
            hardware,
            tail: 0,
            sequence: 0,
            poisoned: false,
            enabled: false,
        }
    }
    pub fn hardware(&self) -> &H {
        &self.hardware
    }
    pub fn hardware_mut(&mut self) -> &mut H {
        &mut self.hardware
    }
    pub fn poisoned(&self) -> bool {
        self.poisoned
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    /// # Safety
    /// Every requester covered by this IOMMU is quiesced with bus mastering,
    /// ATS and device interrupt generation disabled. Firmware ownership is over;
    /// no other CPU/driver can touch this unit or its private coherent buffers.
    pub unsafe fn enable(&mut self) -> Result<(), Error> {
        self.enable_policy(true)
    }
    /// # Safety
    /// Only the controlled QEMU DMA diagnostic may call this. The caller owns
    /// the complete verified topology, has stopped every DMA producer and masked
    /// device interrupts, and excludes SMI generation and physical hardware.
    /// This proves DMA translation only, never SMI or interrupt isolation.
    #[cfg(any(test, feature = "qemu-dma-probe"))]
    pub unsafe fn enable_qemu_dma_probe(&mut self) -> Result<(), Error> {
        self.enable_policy(false)
    }
    unsafe fn enable_policy(&mut self, require_smi_filter: bool) -> Result<(), Error> {
        if self.enabled || self.poisoned {
            return Err(Error::Busy);
        }
        let initial_control = self.hardware.read_register(CONTROL)?;
        // Reject unrelated state before reading support for the two baseline features.
        if rejected_control_bits(initial_control, BLK_STOP_MARK_SUP | EPH_SUP) != 0
            || rejected_status_bits(self.hardware.read_register(STATUS)?) != 0
        {
            return Err(Error::Busy);
        }
        // SMIs bypass DTE interrupt controls. Reject units without an enforceable filter.
        let features = self.hardware.read_register(EXTENDED_FEATURES)?;
        if rejected_control_bits(initial_control, features) != 0 {
            return Err(Error::Busy);
        }
        let count = (features >> 18) & 7;
        if !supports_invalidate_all(features)
            || require_smi_filter && !supports_smi_filter(features)
        {
            return Err(Error::Invalid);
        }
        for index in 0..if require_smi_filter {
            1usize << count
        } else {
            0
        } {
            let register = 0x60 + index * 8;
            self.hardware.write_register(register, 0)?;
            // A firmware-locked valid allow entry cannot be taken over safely.
            if self.hardware.read_register(register)? & (1 << 16) != 0 {
                return Err(Error::Busy);
            }
        }
        for rid in 0..DEVICE_COUNT {
            for (word, value) in DENY.into_iter().enumerate() {
                self.hardware
                    .write(Buffer::Devices, rid * 32 + word * 8, value)?;
            }
        }
        for buffer in [
            Buffer::Commands,
            Buffer::Events,
            Buffer::Completion,
            Buffer::Root,
            Buffer::Leaves,
            Buffer::Interrupts,
        ] {
            let size = if buffer == Buffer::Leaves {
                512 * PAGE
            } else {
                PAGE
            };
            for at in (0..size).step_by(8) {
                self.hardware.write(buffer, at, 0)?;
            }
        }
        // Every subordinate 4KiB table is preallocated. No mapping operation allocates.
        let leaves = self.hardware.physical(Buffer::Leaves);
        for index in 0..512 {
            self.hardware.write(
                Buffer::Root,
                index * 8,
                directory(leaves + (index * PAGE) as u64)?,
            )?;
        }
        self.hardware.write_register(
            0,
            device_table_base(self.hardware.physical(Buffer::Devices))?,
        )?;
        self.hardware
            .write_register(8, ring_base(self.hardware.physical(Buffer::Commands))?)?;
        self.hardware
            .write_register(0x10, ring_base(self.hardware.physical(Buffer::Events))?)?;
        // Disable exclusion ranges; every byte goes through the deny-default DTEs.
        self.hardware.write_register(0x20, 0)?;
        self.hardware.write_register(0x28, 0)?;
        for register in [COMMAND_HEAD, COMMAND_TAIL, EVENT_HEAD, EVENT_TAIL] {
            self.hardware.write_register(register, 0)?;
        }
        self.hardware.fence();
        // Once this write is attempted the caller must retain buffers even on error.
        self.enabled = true;
        let control = (if require_smi_filter {
            ENABLE
        } else {
            ENABLE & !((1 << 22) | (1 << 24))
        }) | preserved_control_bits(initial_control, features);
        let result = self
            .hardware
            .write_register(CONTROL, control)
            .and_then(|_| {
                if self.hardware.read_register(CONTROL)? & control != control {
                    return Err(Error::Fault);
                }
                // Disabled translation does not imply empty hardware caches.
                self.submit(Command::invalidate_all())?;
                self.complete()
            });
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    fn ensure(&self) -> Result<(), Error> {
        if self.poisoned || !self.enabled {
            Err(Error::Fault)
        } else {
            Ok(())
        }
    }
    fn submit(&mut self, command: Command) -> Result<(), Error> {
        let next = (self.tail + 16) & (PAGE - 1);
        let head = self.hardware.read_register(COMMAND_HEAD)?;
        if head >= PAGE as u64 || head & 15 != 0 {
            return Err(Error::Fault);
        }
        if next == head as usize {
            return Err(Error::Busy);
        }
        self.hardware
            .write(Buffer::Commands, self.tail, command.0[0])?;
        self.hardware
            .write(Buffer::Commands, self.tail + 8, command.0[1])?;
        self.hardware.fence();
        self.hardware.write_register(COMMAND_TAIL, next as u64)?;
        self.tail = next;
        Ok(())
    }
    fn complete(&mut self) -> Result<(), Error> {
        let sequence = self.sequence.checked_add(1).ok_or(Error::Fault)?;
        self.sequence = sequence;
        let mut deadline = self.hardware.deadline(COMPLETION_TIMEOUT_US)?;
        self.submit(Command::completion(
            self.hardware.physical(Buffer::Completion),
            sequence,
        )?)?;
        loop {
            self.hardware.fence();
            self.check_faults()?;
            if self.hardware.expired(&mut deadline)? {
                return Err(Error::Timeout);
            }
            if self.hardware.read(Buffer::Completion, 0)? == sequence {
                return Ok(());
            }
            core::hint::spin_loop();
        }
    }
    fn synchronize(&mut self, rid: u16, domain: u16) -> Result<(), Error> {
        let result = self
            .submit(Command::invalidate_device(rid))
            .and_then(|_| self.submit(Command::invalidate_interrupt(rid)))
            .and_then(|_| self.submit(Command::invalidate_domain(domain)))
            .and_then(|_| self.complete());
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    /// Caller has masked/reset this requester; it may still have old cached DMA.
    pub fn deny(&mut self, rid: u16, domain: u16) -> Result<(), Error> {
        self.ensure()?;
        for (word, value) in DENY.into_iter().enumerate() {
            self.hardware
                .write(Buffer::Devices, rid as usize * 32 + word * 8, value)?;
        }
        self.hardware.fence();
        self.synchronize(rid, domain)
    }
    pub fn assign(&mut self, rid: u16, domain: u16, vector: u8, apic: u8) -> Result<(), Error> {
        self.ensure()?;
        let entry = device_entry(
            self.hardware.physical(Buffer::Root),
            self.hardware.physical(Buffer::Interrupts),
            domain,
        )?;
        self.hardware
            .write(Buffer::Interrupts, 0, interrupt(vector, apic)? as u64)?;
        // Publish word zero last, following DTE update ordering. Requester stays masked.
        for word in [1, 2, 3, 0] {
            self.hardware
                .write(Buffer::Devices, rid as usize * 32 + word * 8, entry[word])?;
        }
        self.hardware.fence();
        self.synchronize(rid, domain)
    }
    pub fn map(
        &mut self,
        iova: usize,
        frames: &[u64],
        permissions: u64,
        domain: u16,
    ) -> Result<(), Error> {
        self.ensure()?;
        let bytes = frames.len().checked_mul(PAGE).ok_or(Error::Invalid)?;
        if frames.is_empty()
            || iova == 0
            || iova & (PAGE - 1) != 0
            || iova.checked_add(bytes).is_none_or(|end| end > IOVA_LIMIT)
        {
            return Err(Error::Invalid);
        }
        for (index, frame) in frames.iter().enumerate() {
            leaf(*frame, permissions)?;
            if self
                .hardware
                .read(Buffer::Leaves, (iova / PAGE + index) * 8)?
                != 0
            {
                return Err(Error::Busy);
            }
        }
        for (index, frame) in frames.iter().enumerate() {
            self.hardware.write(
                Buffer::Leaves,
                (iova / PAGE + index) * 8,
                leaf(*frame, permissions)?,
            )?;
        }
        self.hardware.fence();
        let result = self
            .submit(Command::invalidate_domain(domain))
            .and_then(|_| self.complete());
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    pub fn unmap(&mut self, iova: usize, length: usize, domain: u16) -> Result<(), Error> {
        self.ensure()?;
        if length == 0
            || (iova | length) & (PAGE - 1) != 0
            || iova.checked_add(length).is_none_or(|end| end > IOVA_LIMIT)
        {
            return Err(Error::Invalid);
        }
        for index in iova / PAGE..(iova + length) / PAGE {
            if self.hardware.read(Buffer::Leaves, index * 8)? == 0 {
                return Err(Error::Invalid);
            }
        }
        for index in iova / PAGE..(iova + length) / PAGE {
            self.hardware.write(Buffer::Leaves, index * 8, 0)?;
        }
        self.hardware.fence();
        let result = self
            .submit(Command::invalidate_domain(domain))
            .and_then(|_| self.complete());
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    /// Inspect, but never acknowledge or recover from, the first QEMU DMA fault.
    /// QEMU's event access bits differ from the physical AMD RW encoding.
    #[cfg(any(test, feature = "qemu-dma-probe"))]
    pub fn qemu_dma_fault(&mut self) -> Result<Option<QemuDmaFault>, Error> {
        self.ensure()?;
        self.poisoned = true;
        let status = self.hardware.read_register(STATUS)?;
        let head = self.hardware.read_register(EVENT_HEAD)?;
        let tail = self.hardware.read_register(EVENT_TAIL)?;
        if status & 1 != 0 || head >= PAGE as u64 || tail >= PAGE as u64 || (head | tail) & 15 != 0
        {
            return Err(Error::Fault);
        }
        if head == tail {
            if status & 2 != 0 {
                return Err(Error::Fault);
            }
            self.poisoned = false;
            return Ok(None);
        }
        self.hardware.fence();
        let word = self.hardware.read(Buffer::Events, head as usize)?;
        let address = self.hardware.read(Buffer::Events, head as usize + 8)?;
        let info = (word >> 48) as u16;
        if info >> 12 != 2 || info & 3 == 0 || info & 0x0ffc != 8 {
            return Err(Error::Fault);
        }
        Ok(Some(QemuDmaFault {
            requester: word as u16,
            address,
            permissions: (info & 3) as u8,
        }))
    }
    /// Faults are never hidden: any pending event quarantines the assignment.
    pub fn check_faults(&mut self) -> Result<(), Error> {
        self.ensure()?;
        let result = (|| {
            if self.hardware.read_register(STATUS)? & 3 != 0
                || self.hardware.read_register(EVENT_HEAD)?
                    != self.hardware.read_register(EVENT_TAIL)?
            {
                return Err(Error::Fault);
            }
            Ok(())
        })();
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
}

/// Static evidence only; this does not establish ownership or filter enforcement.
pub fn register_preflight_clear(control: u64, status: u64, features: u64, locked: usize) -> bool {
    locked == 0
        && rejected_control_bits(control, features) == 0
        && rejected_status_bits(status) == 0
        && supports_invalidate_all(features)
        && supports_smi_filter(features)
}
