use baryon_format::*;
use zeroize::Zeroizing;
#[derive(Default, Clone)]
pub struct Ram(pub Vec<u8>);
impl Storage for Ram {
    fn extent(&self) -> Result<u64> {
        Ok(self.0.len() as u64)
    }
    fn read(&mut self, at: u64, o: &mut [u8]) -> Result<()> {
        let a = usize::try_from(at).map_err(|_| Error::Io)?;
        let e = a.checked_add(o.len()).ok_or(Error::Io)?;
        o.copy_from_slice(self.0.get(a..e).ok_or(Error::Io)?);
        Ok(())
    }
    fn write(&mut self, at: u64, d: &[u8]) -> Result<()> {
        let a = at as usize;
        let e = a + d.len();
        assert!(e < 1 << 24);
        self.0.resize(self.0.len().max(e), 0);
        self.0[a..e].copy_from_slice(d);
        Ok(())
    }
    fn trim(&mut self, n: u64) -> Result<()> {
        self.0.truncate(n as usize);
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
pub struct Ring(pub Option<Head>);
impl Keyring for Ring {
    fn random(&mut self, o: &mut [u8]) -> Result<()> {
        o.fill(0);
        Ok(())
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Ok(vec![[0; 72]; 3])
    }
    fn key(&mut self, _: &[u8; 16], _: &[Envelope], _: Domain) -> Result<Secret> {
        Ok(Zeroizing::new([0; 32]))
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(self.0)
    }
    fn publish(&mut self, expected: Option<Head>, n: Head) -> Result<()> {
        assert!(expected == self.0, "publish over another head");
        self.0 = Some(n);
        Ok(())
    }
}
