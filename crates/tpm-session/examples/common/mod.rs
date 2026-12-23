//! A disposable local swtpm (TEST only), shared by the examples.
use nieuw_os_tpm_crb::codec::MAX_RESPONSE;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

pub type Io = Result<usize, String>;

pub struct Tpm {
    socket: UnixStream,
    control: UnixStream,
    child: Child,
}
impl Drop for Tpm {
    /// Control-channel CMD_SHUTDOWN: a sandbox may refuse signals, and `wait`
    /// after a refused kill never returns.
    fn drop(&mut self) {
        let mut result = [0; 4];
        let sent = self.control.write_all(&[0, 0, 0, 3]).is_ok();
        if sent && self.control.read_exact(&mut result).is_ok() || self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
    }
}
fn connect(path: &Path) -> Result<UnixStream, String> {
    let start = Instant::now();
    loop {
        match UnixStream::connect(path) {
            Ok(socket) => {
                let wait = Some(Duration::from_secs(10));
                socket.set_read_timeout(wait).map_err(|e| e.to_string())?;
                return Ok(socket);
            }
            Err(e) if start.elapsed() > Duration::from_secs(5) => {
                return Err(format!("connect: {e}"))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}
impl Tpm {
    pub fn start(binary: &str, dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir.join("state")).map_err(|e| e.to_string())?;
        let mut child = Command::new(binary)
            .current_dir(dir)
            .args(["socket", "--tpm2", "--tpmstate", "dir=state"])
            .args(["--server", "type=unixio,path=tpm.sock"])
            .args(["--ctrl", "type=unixio,path=ctrl.sock,mode=0600"])
            .args(["--flags", "not-need-init,startup-clear"])
            .spawn()
            .map_err(|e| format!("swtpm: {e}"))?;
        let sockets = connect(&dir.join("ctrl.sock"))
            .and_then(|control| Ok((control, connect(&dir.join("tpm.sock"))?)));
        match sockets {
            Ok((control, socket)) => Ok(Self {
                socket,
                control,
                child,
            }),
            Err(e) => {
                // Some hosts refuse signals to swtpm; waiting for it would then never end.
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                Err(e)
            }
        }
    }
    pub fn submit(&mut self, command: &[u8], response: &mut [u8; MAX_RESPONSE]) -> Io {
        self.socket.write_all(command).map_err(|e| e.to_string())?;
        let mut read = |b: &mut [u8]| self.socket.read_exact(b).map_err(|e| e.to_string());
        read(&mut response[..10])?;
        let size = u32::from_be_bytes(response[2..6].try_into().unwrap()) as usize;
        read(response.get_mut(10..size).ok_or("response size")?)?;
        Ok(size)
    }
}
