bitflags::bitflags! {
    /// The features in ECX of leaf 1.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FeatureEcx: u32 {
        /// The local APIC supports x2APIC mode, where its registers are MSRs.
        const X2APIC = 1 << 21;
        /// The timer of the local APIC supports TSC-deadline mode, where it
        /// fires once the TSC reaches a deadline.
        const TSC_DEADLINE = 1 << 24;
    }
}

impl FeatureEcx {
    /// The leaf with the basic features.
    const LEAF: u32 = 1;

    /// Reads the features.
    pub fn read() -> Self {
        Self::from_bits_retain(core::arch::x86_64::__cpuid(Self::LEAF).ecx)
    }
}

bitflags::bitflags! {
    /// The features in EDX of leaf 1.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FeatureEdx: u32 {
        /// The CPU has a local APIC.
        const APIC = 1 << 9;
    }
}

impl FeatureEdx {
    /// See [`FeatureEcx::LEAF`].
    const LEAF: u32 = FeatureEcx::LEAF;

    /// Reads the features.
    pub fn read() -> Self {
        Self::from_bits_retain(core::arch::x86_64::__cpuid(Self::LEAF).edx)
    }
}

bitflags::bitflags! {
    /// The features in EDX of leaf `0x8000_0001`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ExtendedFeatureEdx: u32 {
        /// The page tables support 1 GiB pages.
        const PAGE_1GB = 1 << 26;
    }
}

impl ExtendedFeatureEdx {
    /// The leaf with the extended features, which all x86-64 CPUs have, as
    /// it reports long mode.
    const LEAF: u32 = 0x8000_0001;

    /// Reads the features.
    pub fn read() -> Self {
        Self::from_bits_retain(core::arch::x86_64::__cpuid(Self::LEAF).edx)
    }
}

bitflags::bitflags! {
    /// The features in EDX of leaf `0x8000_0007`, the advanced power
    /// management.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PowerManagementEdx: u32 {
        /// The TSC counts at a constant rate in all power states.
        const INVARIANT_TSC = 1 << 8;
    }
}

impl PowerManagementEdx {
    /// The leaf with the advanced power management features.
    const LEAF: u32 = 0x8000_0007;

    /// Reads the features, which are empty if the CPU does not have the
    /// leaf.
    pub fn read() -> Self {
        // The leaf with the highest extended leaf.
        if core::arch::x86_64::__cpuid(0x8000_0000).eax < Self::LEAF {
            return Self::empty();
        }
        Self::from_bits_retain(core::arch::x86_64::__cpuid(Self::LEAF).edx)
    }
}
