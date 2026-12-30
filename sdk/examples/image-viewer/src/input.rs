//! The native input boundary, also exercised through the real INP1 service.
use nieuw_os_image_viewer::Viewer;
use nieuw_os_input_client::{AckOutcome, CancelReason, Event, Offer, Session, Transport};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Session(nieuw_os_input_client::Error),
    Viewer(nieuw_os_image_viewer::Error),
}

pub fn apply<T: Transport>(
    viewer: &mut Viewer<'_>,
    session: &mut Session<T>,
    offer: &Offer,
) -> Result<AckOutcome, Error> {
    // ACK borrows the offer. Lost focus, a retired service or an uncertain
    // response must never commit the old zoom, drag or close action.
    let outcome = session.ack(offer).map_err(Error::Session)?;
    if outcome == AckOutcome::Acknowledged && matches!(offer.event(), Event::Appearance { .. }) {
        if nieuw_os_graphics::text::labels::set_language(offer.language()) {
            viewer.language_changed().map_err(Error::Viewer)?;
        }
        viewer
            .set_text_percent(offer.text_percent())
            .map_err(Error::Viewer)?;
    }
    let event = match outcome {
        AckOutcome::Acknowledged => offer.event(),
        AckOutcome::Superseded => Event::Cancel(CancelReason::Resync),
    };
    viewer
        .input_with_theme(event, offer.light())
        .map_err(Error::Viewer)?;
    Ok(outcome)
}
