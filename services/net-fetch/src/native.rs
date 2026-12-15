//! NET1 adapter. The session's owner/epoch-bound grant is the only authority;
//! this module adds none and maps service statuses one to one.
use crate::{Recv, Transport, TransportError, MAX_ADDRESSES, RECEIVE};
use nieuw_os_catalog_client::Transport as Ipc;
use nieuw_os_net_client::{Connection, Error, Read, Session, Status, DATA, MAX_RESOLVED};

const _: () = assert!(MAX_RESOLVED == MAX_ADDRESSES && DATA <= RECEIVE);

fn map(error: Error) -> TransportError {
    match error {
        Error::Service(Status::Again) => TransportError::Again,
        Error::Service(Status::NotFound) => TransportError::NotFound,
        Error::Service(Status::Access) => TransportError::Denied,
        Error::Service(Status::Timeout) => TransportError::Timeout,
        Error::Service(Status::Closed) | Error::Closed => TransportError::Closed,
        Error::Service(Status::Busy) => TransportError::Busy,
        Error::Service(Status::Exhausted) | Error::Exhausted => TransportError::Exhausted,
        Error::Service(Status::ServerFailure) => TransportError::ServerFailure,
        Error::Service(Status::Uncertain) | Error::Uncertain => TransportError::Uncertain,
        _ => TransportError::Failed,
    }
}

impl<T: Ipc> Transport for Session<T> {
    type Connection = Connection;
    fn resolve(
        &mut self,
        host: &str,
        out: &mut [[u8; 4]; MAX_ADDRESSES],
    ) -> Result<usize, TransportError> {
        Session::resolve(self, host, out).map_err(map)
    }
    fn open(
        &mut self,
        address: [u8; 4],
        port: u16,
        timeout_ticks: u32,
    ) -> Result<Connection, TransportError> {
        Session::open(self, address, port, timeout_ticks).map_err(map)
    }
    fn send(&mut self, connection: Connection, data: &[u8]) -> Result<usize, TransportError> {
        // NET1 carries at most one DATA payload per request.
        Session::send(self, connection, &data[..data.len().min(DATA)]).map_err(map)
    }
    fn receive(&mut self, connection: Connection, out: &mut [u8]) -> Result<Recv, TransportError> {
        match Session::receive(self, connection, out) {
            Ok(Read::Data(n)) => Ok(Recv::Data(n)),
            Ok(Read::End) => Ok(Recv::End),
            Err(Error::Service(Status::Again)) => Ok(Recv::Again),
            Err(e) => Err(map(e)),
        }
    }
    fn close(&mut self, connection: Connection) -> Result<(), TransportError> {
        Session::close(self, connection).map_err(map)
    }
}
