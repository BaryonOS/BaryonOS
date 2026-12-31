// Compile the real kernel ACPI reader and run its unit tests on the host. Neither stub is reached.
#![allow(dead_code, unexpected_cfgs)]

mod paging {
    pub struct Paging;
    impl Paging {
        /// # Safety
        /// Never called on the host.
        pub unsafe fn read_firmware(
            &mut self,
            _address: u64,
            _output: &mut [u8],
        ) -> Result<(), kernel_core::Error> {
            unreachable!()
        }
    }
}

mod serial {
    pub fn write(_text: &[u8]) {
        unreachable!()
    }
}

#[path = "../../../kernel/src/m2/acpi.rs"]
mod native_acpi;
