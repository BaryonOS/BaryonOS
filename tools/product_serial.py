"""Line framing shared by live product checks and cold-boot evidence."""


def normalise_serial(raw: bytes) -> bytes:
    # A pure CR console has complete CR-terminated records. Once LF has
    # appeared, a trailing CR can be the first half of a split CRLF.
    if b"\n" not in raw:
        return raw.replace(b"\r", b"\n")
    body = raw.removesuffix(b"\r")
    return body.replace(b"\r\n", b"\n").replace(b"\r", b"\n") + raw[len(body):]
