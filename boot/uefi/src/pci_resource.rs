//! Read firmware-assigned BAR bounds without probing an active controller.
#[cfg(any(test, feature = "xhci-handoff-probe"))]
use crate::abi::pci_resource::{self, ControllerResource};
use crate::uefi::{self, BootServices, Guid, Handle, Status};
use core::{ffi::c_void, ptr};
const PCI_IO: Guid = Guid {
    data1: 0x4cf5b200,
    data2: 0x68b8,
    data3: 0x4ca5,
    data4: [0x9e, 0xec, 0xb2, 0x3e, 0x3f, 0x50, 0x02, 0x9a],
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(test, feature = "xhci-handoff-probe"))]
pub struct CaptureError {
    pub stage: &'static str,
    pub status: Status,
    pub raw_bar: Option<u64>,
    pub descriptor: [u8; 48],
    pub descriptor_len: usize,
}
#[cfg(any(test, feature = "xhci-handoff-probe"))]
impl CaptureError {
    fn new() -> Self {
        Self {
            stage: "locate PCI handles",
            status: 0,
            raw_bar: None,
            descriptor: [0; 48],
            descriptor_len: 0,
        }
    }
}
#[repr(C)]
struct PciIo {
    functions: [usize; 18],
    rom_size: u64,
    rom_image: *mut c_void,
}
impl PciIo {
    #[cfg(any(test, feature = "xhci-handoff-probe"))]
    unsafe fn read(&mut self, offset: u32, output: &mut [u32]) -> Result<(), Status> {
        let f: extern "efiapi" fn(*mut Self, u32, u32, usize, *mut c_void) -> Status =
            core::mem::transmute(self.functions[6]);
        status(f(self, 2, offset, output.len(), output.as_mut_ptr().cast()))
    }
    #[cfg(any(test, feature = "pci-config-probe"))]
    unsafe fn read_value(&mut self, offset: usize, width: usize) -> Result<u32, Status> {
        let encoding = match width {
            1 => 0,
            2 => 1,
            4 => 2,
            _ => return Err(uefi::UNSUPPORTED),
        };
        if offset & (width - 1) != 0 || offset.checked_add(width).is_none_or(|n| n > 4096) {
            return Err(uefi::LOAD_ERROR);
        }
        let f: extern "efiapi" fn(*mut Self, u32, u32, usize, *mut c_void) -> Status =
            core::mem::transmute(self.functions[6]);
        let mut value = 0u32;
        status(f(
            self,
            encoding,
            offset as u32,
            1,
            ptr::addr_of_mut!(value).cast(),
        ))?;
        Ok(value)
    }
    unsafe fn location(&mut self) -> Result<(u16, u8, u8, u8), Status> {
        let f: extern "efiapi" fn(
            *mut Self,
            *mut usize,
            *mut usize,
            *mut usize,
            *mut usize,
        ) -> Status = core::mem::transmute(self.functions[14]);
        let (mut segment, mut bus, mut slot, mut function) = (0, 0, 0, 0);
        status(f(self, &mut segment, &mut bus, &mut slot, &mut function))?;
        if segment > u16::MAX as usize || bus > 255 || slot > 31 || function > 7 {
            return Err(uefi::LOAD_ERROR);
        }
        Ok((segment as u16, bus as u8, slot as u8, function as u8))
    }
    #[cfg(any(test, feature = "xhci-handoff-probe"))]
    unsafe fn resource(
        &mut self,
        services: &mut BootServices,
        raw: u64,
        detail: &mut CaptureError,
    ) -> Result<(u64, u64), Status> {
        let f: extern "efiapi" fn(*mut Self, u8, *mut u64, *mut *mut c_void) -> Status =
            core::mem::transmute(self.functions[16]);
        let mut resources = ptr::null_mut();
        detail.stage = "GetBarAttributes";
        let result = f(self, 0, ptr::null_mut(), &mut resources);
        if result != uefi::SUCCESS {
            return Err(result);
        }
        detail.stage = "BAR descriptor pointer";
        if resources.is_null() {
            return Err(uefi::LOAD_ERROR);
        }
        // The firmware protocol owns the returned allocation and descriptor contract.
        let head = core::slice::from_raw_parts(resources.cast::<u8>(), 3);
        detail.descriptor[..3].copy_from_slice(head);
        detail.descriptor_len = 3;
        detail.stage = "BAR descriptor shape";
        let parsed = if head == [0x8a, 43, 0] {
            detail
                .descriptor
                .copy_from_slice(core::slice::from_raw_parts(resources.cast::<u8>(), 48));
            detail.descriptor_len = 48;
            detail.stage = "BAR descriptor values";
            pci_resource::descriptor(core::slice::from_raw_parts(resources.cast::<u8>(), 48), raw)
                .map_err(|_| uefi::LOAD_ERROR)
        } else {
            Err(uefi::LOAD_ERROR)
        };
        if let Err(error) = status(services.free_pool(resources.cast())) {
            detail.stage = "free BAR descriptor";
            return Err(error);
        }
        parsed
    }
}
/// # Safety
/// Called before ExitBootServices with exclusive firmware protocol access.
#[cfg(any(test, feature = "pci-config-probe"))]
pub unsafe fn capture_root(
    services: *mut BootServices,
    record: &mut crate::abi::pci_probe::Record,
) -> Result<(), Status> {
    let services = &mut *services;
    let locate: extern "efiapi" fn(
        u32,
        *const Guid,
        *mut c_void,
        *mut usize,
        *mut *mut Handle,
    ) -> Status = core::mem::transmute(services.functions[36]);
    let mut count = 0;
    let mut handles = ptr::null_mut();
    let mut located_success = false;
    let result = (|| {
        status(locate(
            2,
            &PCI_IO,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        ))?;
        located_success = true;
        if handles.is_null() || count == 0 || count > 4096 {
            return Err(uefi::LOAD_ERROR);
        }
        let mut found: Option<*mut PciIo> = None;
        for &handle in core::slice::from_raw_parts(handles, count) {
            let mut interface: *mut c_void = ptr::null_mut();
            status(services.handle_protocol(handle, &PCI_IO, &mut interface))?;
            if interface.is_null() || interface.addr() & (core::mem::align_of::<PciIo>() - 1) != 0 {
                return Err(uefi::LOAD_ERROR);
            }
            let pci = &mut *interface.cast::<PciIo>();
            if pci.location()? == (0, 0, 0, 0) {
                if found.is_some() {
                    return Err(uefi::LOAD_ERROR);
                }
                found = Some(pci);
            }
        }
        let pci = &mut *found.ok_or(uefi::NOT_FOUND)?;
        let identity = pci.read_value(0, 4)?;
        if matches!(identity as u16, 0 | 0xffff) || pci.read_value(8, 4)? >> 8 != 0x060000 {
            return Err(uefi::LOAD_ERROR);
        }
        record.capture(0, |offset, width| {
            pci.read_value(offset, width)
                .map_err(|status| status as u64)
        });
        Ok(())
    })();
    let freed = if !located_success || handles.is_null() {
        Ok(())
    } else {
        status(services.free_pool(handles.cast()))
    };
    let result = result.and(freed);
    if let Err(error) = result {
        record.capture(0, |_, _| Err(error as u64));
    }
    result
}
fn status(value: Status) -> Result<(), Status> {
    if value == uefi::SUCCESS {
        Ok(())
    } else {
        Err(value)
    }
}
/// # Safety
/// Called before ExitBootServices with exclusive firmware protocol access.
#[cfg(any(test, feature = "xhci-handoff-probe"))]
pub unsafe fn discover(services: *mut BootServices) -> Result<ControllerResource, CaptureError> {
    let mut detail = CaptureError::new();
    capture(services, &mut detail).map_err(|status| {
        detail.status = status;
        detail
    })
}
#[cfg(any(test, feature = "xhci-handoff-probe"))]
unsafe fn capture(
    services: *mut BootServices,
    detail: &mut CaptureError,
) -> Result<ControllerResource, Status> {
    let services = &mut *services;
    let locate: extern "efiapi" fn(
        u32,
        *const Guid,
        *mut c_void,
        *mut usize,
        *mut *mut Handle,
    ) -> Status = core::mem::transmute(services.functions[36]);
    let mut count = 0;
    let mut handles = ptr::null_mut();
    status(locate(
        2,
        &PCI_IO,
        ptr::null_mut(),
        &mut count,
        &mut handles,
    ))?;
    detail.stage = "PCI handle buffer";
    if handles.is_null() {
        return Err(uefi::LOAD_ERROR);
    }
    let result = (|| {
        detail.stage = "PCI handle count";
        if count == 0 || count > 4096 {
            return Err(uefi::LOAD_ERROR);
        }
        let target = pci_resource::selected_identity(cfg!(feature = "xhci-target-msi"));
        let mut found = None;
        for &handle in core::slice::from_raw_parts(handles, count) {
            detail.raw_bar = None;
            detail.descriptor_len = 0;
            detail.descriptor = [0; 48];
            detail.stage = "PCI I/O protocol";
            let mut interface = ptr::null_mut();
            status(services.handle_protocol(handle, &PCI_IO, &mut interface))?;
            detail.stage = "PCI I/O protocol pointer";
            if interface.is_null() || interface.addr() & (core::mem::align_of::<PciIo>() - 1) != 0 {
                return Err(uefi::LOAD_ERROR);
            }
            let pci = &mut *interface.cast::<PciIo>();
            let mut config = [0u32; 16];
            detail.stage = "PCI configuration read";
            pci.read(0, &mut config)?;
            if (config[0] as u16, (config[0] >> 16) as u16) != target || config[2] >> 8 != 0x0c0330
            {
                continue;
            }
            detail.stage = "duplicate target";
            if found.is_some() {
                return Err(uefi::LOAD_ERROR);
            }
            detail.stage = "target header";
            if config[3] >> 16 & 0x7f != 0 {
                return Err(uefi::LOAD_ERROR);
            }
            detail.stage = "BAR type";
            let raw_bar = match (config[4] >> 1) & 3 {
                0 => config[4] as u64,
                2 => config[4] as u64 | ((config[5] as u64) << 32),
                _ => return Err(uefi::LOAD_ERROR),
            };
            detail.raw_bar = Some(raw_bar);
            let (base, length) = pci.resource(services, raw_bar, detail)?;
            detail.stage = "PCI location";
            let (segment, bus, slot, function) = pci.location()?;
            let record = ControllerResource {
                version: 1,
                flags: 0,
                base,
                length,
                raw_bar,
                segment,
                vendor: target.0,
                device: target.1,
                command_snapshot: config[1] as u16,
                bus,
                slot,
                function,
                bar_index: 0,
                class_revision: config[2],
                reserved: [0; 2],
            };
            detail.stage = "controller resource validation";
            record.validate().map_err(|_| uefi::LOAD_ERROR)?;
            found = Some(record);
        }
        if found.is_none() {
            detail.stage = "target not found";
        }
        found.ok_or(uefi::NOT_FOUND)
    })();
    if let Err(error) = status(services.free_pool(handles.cast())) {
        detail.stage = "free PCI handle buffer";
        return Err(error);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[repr(C)]
    struct MockPci {
        protocol: PciIo,
        config: [u32; 1024],
    }
    struct State {
        devices: [MockPci; 2],
        handles: [Handle; 2],
        descriptor: [u8; 48],
        count: usize,
        frees: usize,
        locations: [[usize; 4]; 2],
        reads: Vec<(u32, u32, usize)>,
        failed_read: Option<(u32, u32)>,
        locate_status: Status,
    }
    impl State {
        fn new() -> Self {
            let device = || {
                let mut functions = [0; 18];
                functions[6] = read as *const () as usize;
                functions[14] = location as *const () as usize;
                functions[16] = bar as *const () as usize;
                let mut config = [0; 1024];
                let (vendor, device) =
                    pci_resource::selected_identity(cfg!(feature = "xhci-target-msi"));
                config[0] = (vendor as u32) | ((device as u32) << 16);
                config[2] = 0x0c033000;
                config[4] = 0xf0000004;
                MockPci {
                    protocol: PciIo {
                        functions,
                        rom_size: 0,
                        rom_image: ptr::null_mut(),
                    },
                    config,
                }
            };
            let mut descriptor = [0; 48];
            descriptor[0] = 0x8a;
            descriptor[1] = 43;
            descriptor[6..14].copy_from_slice(&64u64.to_le_bytes());
            descriptor[14..22].copy_from_slice(&0xf0000000u64.to_le_bytes());
            descriptor[22..30].copy_from_slice(&0x3fffu64.to_le_bytes());
            descriptor[38..46].copy_from_slice(&0x4000u64.to_le_bytes());
            descriptor[46] = 0x79;
            Self {
                devices: [device(), device()],
                handles: [ptr::null_mut(); 2],
                descriptor,
                count: 1,
                frees: 0,
                locations: [[0, 1, 0, 0]; 2],
                reads: Vec::new(),
                failed_read: None,
                locate_status: uefi::SUCCESS,
            }
        }
    }
    thread_local! { static STATE:RefCell<State>=RefCell::new(State::new()); }
    extern "efiapi" fn read(
        this: *mut PciIo,
        width: u32,
        offset: u32,
        count: usize,
        out: *mut c_void,
    ) -> Status {
        let fail = STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.reads.push((width, offset, count));
            s.failed_read == Some((width, offset))
        });
        if fail {
            return uefi::UNSUPPORTED;
        }
        assert!(width <= 2);
        let bytes = (1usize << width) * count;
        assert!(offset as usize + bytes <= 4096);
        unsafe {
            ptr::copy_nonoverlapping(
                (*(this.cast::<MockPci>()))
                    .config
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset as usize),
                out.cast(),
                bytes,
            )
        };
        0
    }
    extern "efiapi" fn location(
        this: *mut PciIo,
        s: *mut usize,
        b: *mut usize,
        d: *mut usize,
        f: *mut usize,
    ) -> Status {
        STATE.with(|state| {
            let state = state.borrow();
            let index = state
                .devices
                .iter()
                .position(|p| ptr::eq(ptr::addr_of!(p.protocol), this))
                .unwrap();
            unsafe {
                [*s, *b, *d, *f] = state.locations[index];
            }
        });
        0
    }
    extern "efiapi" fn bar(_: *mut PciIo, index: u8, _: *mut u64, out: *mut *mut c_void) -> Status {
        assert_eq!(index, 0);
        STATE.with(|s| unsafe { *out = s.borrow_mut().descriptor.as_mut_ptr().cast() });
        0
    }
    extern "efiapi" fn locate(
        _: u32,
        _: *const Guid,
        _: *mut c_void,
        count: *mut usize,
        handles: *mut *mut Handle,
    ) -> Status {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            if s.locate_status != uefi::SUCCESS {
                unsafe {
                    *count = usize::MAX;
                    *handles = core::ptr::without_provenance_mut(1);
                }
                return s.locate_status;
            }
            for i in 0..2 {
                s.handles[i] = ptr::addr_of_mut!(s.devices[i]).cast();
            }
            unsafe {
                *count = s.count;
                *handles = s.handles.as_mut_ptr();
            }
            uefi::SUCCESS
        })
    }
    extern "efiapi" fn protocol(handle: Handle, _: *const Guid, out: *mut *mut c_void) -> Status {
        unsafe { *out = handle };
        0
    }
    extern "efiapi" fn free(_: *mut u8) -> Status {
        STATE.with(|s| s.borrow_mut().frees += 1);
        0
    }
    fn run() -> Result<ControllerResource, CaptureError> {
        let mut services: BootServices = unsafe { core::mem::zeroed() };
        services.functions[36] = locate as *const () as usize;
        services.functions[16] = protocol as *const () as usize;
        services.functions[6] = free as *const () as usize;
        unsafe { discover(&mut services) }
    }
    #[test]
    fn capture_matches_unique_controller_and_frees_protocol_buffers() {
        STATE.with(|s| *s.borrow_mut() = State::new());
        let r = run().unwrap();
        assert_eq!((r.base, r.length, r.bus), (0xf0000000, 0x4000, 1));
        STATE.with(|s| assert_eq!(s.borrow().frees, 2));
    }
    #[test]
    fn capture_missing_duplicate_and_malformed_resources_fail() {
        for scenario in 0..3 {
            STATE.with(|s| {
                let mut state = State::new();
                match scenario {
                    0 => state.devices[0].config[0] = 0xffff,
                    1 => state.count = 2,
                    _ => state.descriptor[0] = 0,
                }
                *s.borrow_mut() = state;
            });
            let error = run().unwrap_err();
            assert_eq!(
                error.stage,
                [
                    "target not found",
                    "duplicate target",
                    "BAR descriptor shape"
                ][scenario]
            );
            assert_eq!(
                error.status,
                if scenario == 0 {
                    uefi::NOT_FOUND
                } else {
                    uefi::LOAD_ERROR
                }
            );
            if scenario == 2 {
                assert_eq!(error.raw_bar, Some(0xf0000004));
                assert_eq!(error.descriptor_len, 3);
                assert_eq!(error.descriptor[..3], [0, 43, 0]);
            } else {
                assert_eq!(error.raw_bar, None);
                assert_eq!(error.descriptor_len, 0);
            }
            STATE.with(|s| assert_eq!(s.borrow().frees, if scenario == 0 { 1 } else { 2 }));
        }
    }
    #[test]
    fn descriptor_values_and_record_rejections_preserve_evidence() {
        for record_failure in [false, true] {
            STATE.with(|s| {
                let mut state = State::new();
                if record_failure {
                    state.devices[0].config[4] |= 1;
                } else {
                    state.descriptor[30] = 1;
                }
                *s.borrow_mut() = state;
            });
            let error = run().unwrap_err();
            assert_eq!(
                error.stage,
                if record_failure {
                    "controller resource validation"
                } else {
                    "BAR descriptor values"
                }
            );
            assert_eq!(error.status, uefi::LOAD_ERROR);
            assert_eq!(
                error.raw_bar,
                Some(if record_failure {
                    0xf0000005
                } else {
                    0xf0000004
                })
            );
            assert_eq!(error.descriptor_len, 48);
            STATE.with(|s| {
                let state = s.borrow();
                assert_eq!(error.descriptor, state.descriptor);
                assert_eq!(state.frees, 2);
            });
        }
    }

    fn run_root(record: &mut crate::abi::pci_probe::Record) -> Result<(), Status> {
        let mut services: BootServices = unsafe { core::mem::zeroed() };
        services.functions[36] = locate as *const () as usize;
        services.functions[16] = protocol as *const () as usize;
        services.functions[6] = free as *const () as usize;
        unsafe { capture_root(&mut services, record) }
    }
    fn root_state() -> State {
        let mut state = State::new();
        state.locations[0] = [0; 4];
        state.devices[0].config[0] = 0x14d81022;
        state.devices[0].config[2] = 0x06000000;
        state.devices[0].config[0x100 / 4] = 0x14d81022;
        state
    }
    #[test]
    fn root_capture_uses_real_protocol_widths_and_preserves_echo() {
        use crate::abi::pci_probe::{Record, OFFSETS, WIDTHS};
        STATE.with(|s| *s.borrow_mut() = root_state());
        let mut record = Record::new(0xe0000000);
        run_root(&mut record).unwrap();
        assert!(record.validate());
        for sweep in 0..2 {
            for (wi, _) in WIDTHS.iter().enumerate() {
                for at in [0, OFFSETS.iter().position(|n| *n == 0x100).unwrap()] {
                    let sample = record.samples[Record::index(0, sweep, at, wi)];
                    assert_eq!(
                        (sample.valid, sample.value, sample.status),
                        (1, 0x14d81022, 0)
                    );
                }
            }
        }
        STATE.with(|s| {
            let state = s.borrow();
            assert_eq!(state.frees, 1);
            for width in 0..3 {
                assert!(state.reads.contains(&(width, 0x100, 1)));
            }
            assert!(state.reads.contains(&(0, 0x103, 1)));
            assert!(state.reads.contains(&(1, 0x102, 1)));
            assert!(!state.reads.iter().any(|r| r.2 != 1));
        });
    }
    #[test]
    fn root_capture_rejects_missing_duplicate_and_non_host_before_probe_reads() {
        use crate::abi::pci_probe::Record;
        for scenario in 0..4 {
            STATE.with(|s| {
                let mut state = root_state();
                match scenario {
                    0 => state.locations[0][1] = 1,
                    1 => {
                        state.count = 2;
                        state.locations[1] = [0; 4];
                    }
                    2 => state.devices[0].config[2] = 0x0c033000,
                    _ => state.devices[0].config[0] = u32::MAX,
                }
                *s.borrow_mut() = state;
            });
            let mut record = Record::new(0xe0000000);
            let expected = if scenario == 0 {
                uefi::NOT_FOUND
            } else {
                uefi::LOAD_ERROR
            };
            assert_eq!(run_root(&mut record), Err(expected));
            assert!(record.validate());
            assert!(record.samples[..48]
                .iter()
                .all(|sample| sample.valid == 0 && sample.status == expected as u64));
            STATE.with(|s| {
                let state = s.borrow();
                assert_eq!(state.frees, 1);
                assert!(!state.reads.iter().any(|read| read.1 >= 0x100));
                if scenario < 2 {
                    assert!(state.reads.is_empty());
                }
            });
        }
    }
    #[test]
    fn root_partial_read_failure_does_not_claim_other_widths_failed() {
        use crate::abi::pci_probe::Record;
        STATE.with(|s| {
            let mut state = root_state();
            state.failed_read = Some((0, 0x102));
            *s.borrow_mut() = state;
        });
        let mut record = Record::new(0xe0000000);
        run_root(&mut record).unwrap();
        assert!(record.validate());
        for sweep in 0..2 {
            let byte = record.samples[Record::index(0, sweep, 4, 0)];
            assert_eq!(
                (byte.valid, byte.value, byte.failed_part, byte.status),
                (0, 0, 2, uefi::UNSUPPORTED as u64)
            );
            for wi in [1, 2] {
                assert_eq!(record.samples[Record::index(0, sweep, 4, wi)].valid, 1);
            }
        }
        STATE.with(|s| assert_eq!(s.borrow().frees, 1));
    }
    #[test]
    fn failed_root_locate_does_not_claim_ownership_of_error_outputs() {
        use crate::abi::pci_probe::Record;
        STATE.with(|s| {
            let mut state = root_state();
            state.locate_status = uefi::UNSUPPORTED;
            *s.borrow_mut() = state;
        });
        let mut record = Record::new(0xe0000000);
        assert_eq!(run_root(&mut record), Err(uefi::UNSUPPORTED));
        assert!(record.validate());
        assert!(record.samples[..48]
            .iter()
            .all(|s| s.valid == 0 && s.status == uefi::UNSUPPORTED as u64));
        STATE.with(|s| {
            let state = s.borrow();
            assert_eq!(state.frees, 0);
            assert!(state.reads.is_empty());
        });
    }
}
