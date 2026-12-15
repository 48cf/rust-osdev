use core::arch::asm;

// MSR accesses are not marked `nomem`, as some MSRs make the CPU or a
// hypervisor access memory, so the compiler must not move memory accesses
// across them.

/// Reads the model-specific register `msr`.
///
/// # Safety
///
/// The caller ensures that the MSR exists, as reading another one raises a
/// general protection fault, and that reading it cannot violate memory
/// safety.
pub unsafe fn read(msr: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: Ensured by the caller.
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") msr,
            out("eax") low,
            out("edx") high,
            options(nostack, preserves_flags),
        )
    };
    u64::from(high) << 32 | u64::from(low)
}

/// Writes `value` to the model-specific register `msr`.
///
/// # Safety
///
/// The caller ensures that the MSR exists and accepts the value, as writing
/// another one raises a general protection fault, and that writing it cannot
/// violate memory safety, e.g. by making the hypervisor write to memory that
/// is used otherwise.
pub unsafe fn write(msr: u32, value: u64) {
    // SAFETY: Ensured by the caller.
    unsafe {
        asm!(
            "wrmsr",
            in("ecx") msr,
            in("eax") value as u32,
            in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags),
        )
    };
}
