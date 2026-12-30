use super::{hex, invalid, Runtime};
use esp_idf_svc::sys as s;
use std::ffi::{c_int, c_void};
use std::{io, ptr};

// The provisioned secret supplies entropy even when the radio is disabled.
// The SDK hardware source supplements it. A durable counter separates seeds.
pub struct Drbg(Box<s::mbedtls_ctr_drbg_context>);

unsafe extern "C" fn entropy(_: *mut c_void, out: *mut u8, len: usize) -> c_int {
    unsafe { s::esp_fill_random(out.cast(), len) };
    0
}

impl Drbg {
    pub fn new(rt: &Runtime) -> io::Result<Self> {
        let mut seed = hex(&rt.config.rng_seed_hex)?;
        if seed.len() != 32 || seed.iter().all(|&b| b == 0) {
            return Err(invalid());
        }
        seed.extend_from_slice(&rt.session()?.to_le_bytes());
        let mut rng = Self(Box::default());
        unsafe { s::mbedtls_ctr_drbg_init(&mut *rng.0) };
        let result = unsafe {
            s::mbedtls_ctr_drbg_seed(&mut *rng.0, Some(entropy), ptr::null_mut(), seed.as_ptr(), seed.len())
        };
        for b in &mut seed { unsafe { std::ptr::write_volatile(b, 0) }; }
        if result != 0 { return Err(invalid()); }
        Ok(rng)
    }

    pub fn context(&mut self) -> *mut c_void {
        (&mut *self.0 as *mut s::mbedtls_ctr_drbg_context).cast()
    }

    pub fn fill(&mut self, out: &mut [u8]) -> io::Result<()> {
        for chunk in out.chunks_mut(1024) {
            if unsafe { s::mbedtls_ctr_drbg_random(self.context(), chunk.as_mut_ptr(), chunk.len()) } != 0 {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

impl Drop for Drbg {
    fn drop(&mut self) { unsafe { s::mbedtls_ctr_drbg_free(&mut *self.0) }; }
}

pub fn fill(rt: &Runtime, out: &mut [u8]) -> io::Result<()> {
    Drbg::new(rt)?.fill(out)
}
