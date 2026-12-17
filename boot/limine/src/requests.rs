//! Requests to the bootloader, see the Limine boot protocol.
//!
//! Limine only looks for requests between the start and end markers, and
//! writes the responses into them before jumping to the kernel. The linker
//! script keeps the sections and orders them.

use limine::{
    BaseRevision, RequestsEndMarker, RequestsStartMarker,
    request::{
        ExecutableAddressRequest, FramebufferRequest, HhdmRequest, MemmapRequest, MpRequest,
    },
};

#[used]
#[unsafe(link_section = ".limine_requests_start")]
static START_MARKER: RequestsStartMarker = RequestsStartMarker::new();

/// The base revision of the protocol the kernel is written against.
///
/// Pinned, rather than following the crate's latest, as revisions change
/// what the bootloader sets up (e.g. which memory the HHDM covers).
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static BASE_REVISION: BaseRevision = BaseRevision::with_revision(6);

/// Where the bootloader maps physical memory, which may vary between boots.
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static HHDM: HhdmRequest = HhdmRequest::new();

/// The physical memory, and what it is used for.
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static MEMMAP: MemmapRequest = MemmapRequest::new();

/// Where the kernel is loaded in physical memory.
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static EXECUTABLE_ADDRESS: ExecutableAddressRequest = ExecutableAddressRequest::new();

/// The framebuffers that the bootloader set up, e.g. of the firmware.
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static FRAMEBUFFER: FramebufferRequest = FramebufferRequest::new();

/// The CPUs, which the bootloader starts and parks, as it is present.
///
/// x2APIC mode is requested, as the bootloader disables it otherwise, and
/// then cannot start CPUs whose local APIC IDs do not fit into 8 bits.
#[cfg(target_arch = "x86_64")]
#[used]
#[unsafe(link_section = ".limine_requests")]
pub static MP: MpRequest = MpRequest::new(limine::mp::MP_FLAG_X2APIC);

#[used]
#[unsafe(link_section = ".limine_requests_end")]
static END_MARKER: RequestsEndMarker = RequestsEndMarker::new();
