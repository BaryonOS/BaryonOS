//! Commit app-local input only after the actual INP1 acknowledgement.
//! Shared by the native adapter and its host service integration tests.
use nieuw_os_diagnostics_help::App;
use nieuw_os_input_client::{AckOutcome, CancelReason, Event, Offer, Session, Transport};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Session(nieuw_os_input_client::Error),
    App(nieuw_os_diagnostics_help::Error),
}

pub fn apply<T: Transport>(
    app: &mut App,
    session: &mut Session<T>,
    offer: &Offer,
) -> Result<AckOutcome, Error> {
    // ACK borrows the offer. A rejected or uncertain ACK must never apply its
    // old action: focus/lifecycle cancellation may have superseded the offer.
    let outcome = session.ack(offer).map_err(Error::Session)?;
    let event = match outcome {
        AckOutcome::Acknowledged => offer.event(),
        AckOutcome::Superseded => Event::Cancel(CancelReason::Resync),
    };
    app.input(event).map_err(Error::App)?;
    Ok(outcome)
}
