use core::sync::atomic::{AtomicUsize, Ordering};

use base::VirtualAddress;
use cpu::{Arch, Caching, Cpu, Mmu, PageFlags};
use limine::mp::MpInfo;
use time::Duration;

use crate::requests::MP;

/// How long the boot CPU waits for the other CPUs to come online.
const ONLINE_TIMEOUT: Duration = Duration::from_secs(1);

/// The CPUs that are online, including the boot CPU.
static ONLINE: AtomicUsize = AtomicUsize::new(1);

/// Maps the per-CPU region of the CPU with `index` to new pages.
fn map_region(index: usize) {
    let region = VirtualAddress::new(percpu::region(index).addr());
    let mut tables = mm::kernel_tables().lock();
    for offset in (0..percpu::region_size()).step_by(Arch::PAGE_SIZE as usize) {
        let page = mm::allocate_pages(0).expect("no page is left for a per-CPU region");
        // SAFETY: The page is ours, and nothing else maps the address, as
        // the regions of the other CPUs follow the kernel image, which is
        // mapped last.
        unsafe {
            tables.map(
                region + offset,
                page,
                0,
                PageFlags::READABLE | PageFlags::WRITABLE | PageFlags::GLOBAL,
                Caching::Default,
            )
        }
        .expect("the per-CPU region cannot be mapped");
    }
}

/// Sets up a CPU other than the boot CPU, and parks it with interrupts
/// enabled.
///
/// # Safety
///
/// Only called by the bootloader, with the CPU's index as the extra argument,
/// once [`start_cpus`] mapped the CPU's per-CPU region.
unsafe extern "C" fn start_cpu(info: &MpInfo) -> ! {
    // SAFETY: The kernel's tables map everything this CPU uses, as for the
    // boot CPU: its stack and the bootloader's responses are in
    // bootloader-reclaimable memory, and the direct map covers it.
    unsafe { crate::paging::activate(mm::kernel_tables().lock().root()) };

    let index = info.extra_argument() as usize;
    // SAFETY: `start_cpus` mapped the region for this index, which no other
    // CPU uses, and nothing used per-CPU variables yet on this CPU.
    unsafe { percpu::init_cpu(index) };
    // SAFETY: The per-CPU region was just set up, the kernel's tables are
    // active, and `start_cpus` runs after the controllers and timers are.
    unsafe { arch::init_this_cpu() };

    klog::info!(
        "CPU {index} is online, with local APIC ID {:#x}",
        info.lapic_id
    );
    // Counted once logged, so that the boot CPU's summary comes last.
    ONLINE.fetch_add(1, Ordering::Release);

    loop {
        // SAFETY: The interrupts are set up, and nothing relies on them being
        // disabled.
        unsafe { Arch::enable_interrupts_and_halt() };
    }
}

/// Starts the CPUs other than the boot CPU, and waits for them to come
/// online.
fn start_cpus() {
    let Some(mp) = MP.response() else {
        klog::warn!("Not starting the other CPUs, as the bootloader did not report them");
        return;
    };

    // The indices are dense, unlike the ACPI processor UIDs, so that they
    // index the per-CPU regions.
    let mut count = 1;
    for cpu in mp
        .cpus()
        .iter()
        .filter(|cpu| cpu.lapic_id != mp.bsp_lapic_id)
    {
        map_region(count);
        cpu.bootstrap(start_cpu, count as u64);
        count += 1;
    }

    let deadline = time::now() + ONLINE_TIMEOUT;
    while ONLINE.load(Ordering::Acquire) < count {
        if time::now() >= deadline {
            klog::warn!(
                "Only {} of {count} CPUs came online",
                ONLINE.load(Ordering::Acquire),
            );
            return;
        }
        core::hint::spin_loop();
    }

    klog::info!("All {count} CPUs are online");
}

init::task! {
    name: "limine.start-cpus",
    requires: [&irq::CONTROLLERS_READY, &arch::TIMER_READY],
    entails: [&arch::CPUS_READY],
    run: start_cpus,
}
