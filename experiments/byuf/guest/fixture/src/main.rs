//! Real KEY1 and v7 handlers. Only transport, entropy source and disk are host fixtures.
use baryon_format::Error as Format;
use byuf_project::{Broker, Error, Parts};
use capability_core::Message;
use keyring_core::{wire as key, EntropySource, Service as Keys};
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, VolumeSession},
    EditMode, SaveOutcome,
};
use nieuw_os_keyring_client::{KeyIndex, Session};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
};
use std::{cell::RefCell, io::Read, rc::Rc};
use volume_core::{
    service::Service,
    table::{self, Table},
    upload, wire, Disk, Status, MAX_LENGTH, SECTOR, VOLUME_SECTORS,
};

struct Memory(Vec<[u8; SECTOR]>);
impl Disk for Memory {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        *out = self.0[sector as usize];
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
        self.0[sector as usize] = *data;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        Ok(())
    }
}

struct Noise;
impl EntropySource for Noise {
    fn read(&mut self, out: &mut [u8]) -> Result<(), keyring_core::Status> {
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(out)
            .unwrap();
        Ok(())
    }
}
struct Host {
    keys: Keys,
    volume: Service,
    disk: Memory,
    unsealed: Vec<u8>,
    break_token: bool,
}
type Shared = Rc<RefCell<Host>>;
struct Port(Shared, Option<Received>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, out: &Outgoing) -> Result<(), RuntimeError> {
        let req = Message::decode(out.as_bytes()).unwrap();
        let mut reply = Message::new();
        reply.sender_pid = 2;
        reply.tag = req.tag;
        reply.len = req.len;
        let host = &mut *self.0.borrow_mut();
        match req.tag {
            key::TAG => {
                let header = key::Header::decode(&req.data[..key::SIZE]).unwrap();
                let body = &req.data[key::HEADER..key::HEADER + header.length as usize];
                if header.op == key::UNSEAL_RECORD {
                    assert_eq!(body.len() - key::RECORD_CONTEXT, 72);
                    host.unsealed.push(header.index);
                }
                let data = if endpoint.handle().raw() == ((1u64 << 32) | 3) {
                    key::dispatch_random(
                        &mut host.keys,
                        &mut Noise,
                        0,
                        header.request,
                        &header,
                        body,
                    )
                } else {
                    key::dispatch_domain(&mut host.keys, &mut Noise, 0, &header, body)
                };
                reply.data[..key::SIZE].copy_from_slice(&data);
            }
            upload::TAG => {
                let mut body: [u8; wire::SIZE] = req.data[..wire::SIZE].try_into().unwrap();
                if host.break_token && upload::token(&body) != 0 {
                    let token = upload::token(&body);
                    body = upload::wrap(body, token ^ 1);
                }
                let data = host.volume.handle_for(0, 1, &body, &mut host.disk);
                reply.data[..wire::SIZE].copy_from_slice(&data);
            }
            _ => panic!("unexpected protocol"),
        }
        self.1 = Some(Received::from_bytes(reply.encode(), reply.len as u64)?);
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        Ok(self.1.take().unwrap())
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}
fn send() -> SendEndpoint {
    SendEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 1).unwrap())
}
fn receive() -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 2).unwrap())
}
fn broker(host: &Shared, content: Option<u8>, search: Option<u8>) -> Broker<Port> {
    let session = Session::new(Port(host.clone(), None), 2, 0, send(), receive(), 4).unwrap();
    let key = |i| KeyIndex::new(i).unwrap();
    Broker::new(session, 0, 0, key(1), content.map(key), search.map(key)).unwrap()
}
fn document<'a>(host: &Shared, buffers: &'a mut [Vec<u8>; 3]) -> DocumentSession<'a, Port> {
    let v = VolumeSession::new(Port(host.clone(), None), 17, 2, 0, send(), receive(), 4).unwrap();
    let [draft, original, staging] = buffers;
    DocumentSession::new(
        v,
        EditMode::ReadWrite,
        Buffers {
            draft,
            original,
            staging,
        },
    )
    .unwrap()
}
fn random(host: &Shared) -> impl FnMut(&mut [u8]) -> Result<(), Format> {
    let tx = SendEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 3).unwrap());
    let rx = ReceiveEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 4).unwrap());
    let mut session =
        nieuw_os_keyring_random_client::Session::new(Port(host.clone(), None), tx, rx, 2, 4)
            .unwrap();
    move |out| byuf_project::fill(&mut session, out)
}
fn project(markdown: &[u8]) -> Parts<'_> {
    Parts {
        markdown,
        png: PNG,
        index: b"orchard\t1\n",
    }
}
const PNG: &[u8] = include_bytes!("../../../../../sdk/byuf-project/tests/pixel.png");

fn roundtrip() {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS as usize]);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..4 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    let host = Rc::new(RefCell::new(Host {
        keys,
        volume: Service::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        break_token: false,
    }));
    let buffers = || std::array::from_fn(|_| vec![0; MAX_LENGTH]);
    let text = b"# Orchard report\n";
    {
        let mut mem = buffers();
        let mut doc = document(&host, &mut mem);
        doc.create_available(0, b"report.bin").unwrap();
        let mut user = broker(&host, Some(0), Some(2));
        let mut rng = random(&host);
        let mut large = vec![0; 64896];
        large[..PNG.len()].copy_from_slice(PNG);
        let oversize = Parts {
            png: &large,
            ..project(b"Too large")
        };
        assert_eq!(
            user.save(&mut doc, None, oversize, &mut rng),
            Err(Error::Format(Format::TooLarge))
        );
        assert!(doc.draft().unwrap().contents.is_empty());
        assert_eq!(
            user.save(&mut doc, None, project(b"Draft"), &mut rng),
            Ok(SaveOutcome::Saved { revision: 1 })
        );
        assert_eq!(
            user.save(&mut doc, None, project(text), &mut rng),
            Ok(SaveOutcome::Saved { revision: 2 })
        );
        let sealed = doc.draft().unwrap().contents;
        assert_eq!(&sealed[..4], b"BYUF");
        assert!(sealed.len() <= 64896);
        assert!(!sealed.windows(text.len()).any(|x| x == text));
        std::fs::write("report.bin", sealed).unwrap();
        std::fs::write("sectors", host.borrow().disk.0.as_flattened()).unwrap();
        println!("Sealed project bytes: {}", sealed.len());
    }
}
fn main() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(roundtrip)
        .unwrap()
        .join()
        .unwrap();
}
