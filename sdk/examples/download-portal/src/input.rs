//! App-local delivery boundary, shared by the native shell and host tests.
use nieuw_os_download_portal::{Action, App};
use nieuw_os_input_client::{AckOutcome, CancelReason, Event, Offer, Session, Transport};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Session(nieuw_os_input_client::Error),
    App(nieuw_os_download_portal::Error),
}

pub fn apply<T: Transport>(
    app: &mut App,
    session: &mut Session<T>,
    offer: &Offer,
) -> Result<(AckOutcome, Action), Error> {
    // ACK borrows the offer. Focus/lifecycle changes can supersede an offered
    // key; a rejected or uncertain ACK must not commit an edit or operation.
    let outcome = session.ack(offer).map_err(Error::Session)?;
    if outcome == AckOutcome::Acknowledged
        && matches!(offer.event(), Event::Appearance { .. })
        && nieuw_os_graphics::text::labels::set_language(offer.language())
    {
        app.language_changed().map_err(Error::App)?;
    }
    let action = match outcome {
        AckOutcome::Acknowledged => app
            .input_with_theme(offer.event(), offer.light())
            .map_err(Error::App)?,
        AckOutcome::Superseded => {
            app.input(Event::Cancel(CancelReason::Resync))
                .map_err(Error::App)?;
            Action::None
        }
    };
    Ok((outcome, action))
}
