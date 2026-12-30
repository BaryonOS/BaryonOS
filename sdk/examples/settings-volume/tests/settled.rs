use nieuw_os_settings_core::{MediaError, SettingsMedia, SLOT_LEN};
use nieuw_os_settings_volume_example::VolumeMedia;
use volume_core::{
    client::{Client, Transport},
    wire, Status,
};

struct LostWrite;
impl Transport for LostWrite {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let mut reply = wire::header(request);
        if reply.operation == wire::STAT {
            reply.status = Status::NotFound as i32;
            Ok(wire::encode(&reply, &[]))
        } else {
            Err(Status::Unknown)
        }
    }
}

#[test]
fn unsettled_incident_or_write_blocks_another_system_writer() {
    let mut media = VolumeMedia::new(Client::new(LostWrite, 1, 1), 2);
    assert!(media.settled());
    media.log_write = Some(3);
    assert!(!media.settled());
    media.log_write = None;
    assert!(media.settled());
    assert_eq!(media.write(0, &[0; SLOT_LEN]), Err(MediaError::Io));
    assert!(!media.settled());
    media.log_write = None;
    assert!(!media.settled());
    assert_eq!(media.flush(), Err(MediaError::Io));
}
