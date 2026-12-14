import asyncio
import re
import time
from contextlib import suppress

MAX_HTTP_HEADER_BYTES = 64 * 1024


def remaining(deadline: float) -> float:
    value = deadline - time.monotonic()
    if value <= 0:
        raise asyncio.TimeoutError
    return value


async def read_http_response(
    reader: asyncio.StreamReader,
    deadline: float,
    max_body_bytes: int,
    invalid_message: str,
    too_large_message: str,
) -> tuple[int, dict[str, str], bytes]:
    header_bytes = 0

    async def read_line() -> bytes:
        nonlocal header_bytes
        try:
            line = await asyncio.wait_for(reader.readline(), remaining(deadline))
        except asyncio.LimitOverrunError, ValueError:
            raise RuntimeError(invalid_message) from None
        header_bytes += len(line)
        if not line or header_bytes > MAX_HTTP_HEADER_BYTES or not line.endswith(b"\r\n"):
            raise RuntimeError(invalid_message)
        return line

    status_line = await read_line()
    match = re.fullmatch(rb"HTTP/1\.[01] ([0-9]{3})(?: [^\r\n]*)?\r\n", status_line)
    if not match:
        raise RuntimeError(invalid_message)
    status = int(match.group(1))
    values: dict[str, list[str]] = {}
    while True:
        line = await read_line()
        if line == b"\r\n":
            break
        if line[:1] in (b" ", b"\t") or b":" not in line:
            raise RuntimeError(invalid_message)
        raw_name, raw_value = line[:-2].split(b":", 1)
        try:
            name = raw_name.decode("ascii").lower()
            value = raw_value.decode("iso-8859-1").strip()
        except UnicodeDecodeError:
            raise RuntimeError(invalid_message) from None
        if not re.fullmatch(r"[!#$%&'*+.^_`|~0-9A-Za-z-]+", name):
            raise RuntimeError(invalid_message)
        values.setdefault(name, []).append(value)

    content_lengths = values.get("content-length", [])
    transfer_encodings = values.get("transfer-encoding", [])
    if content_lengths and transfer_encodings:
        raise RuntimeError(invalid_message)
    headers = {name: ", ".join(items) for name, items in values.items()}

    async def read_exactly(size: int) -> bytes:
        try:
            return await asyncio.wait_for(reader.readexactly(size), remaining(deadline))
        except asyncio.IncompleteReadError:
            raise RuntimeError(invalid_message) from None

    if content_lengths:
        lengths = {part.strip() for item in content_lengths for part in item.split(",")}
        if len(lengths) != 1 or not (length := lengths.pop()).isdigit():
            raise RuntimeError(invalid_message)
        size = int(length)
        if size > max_body_bytes:
            raise RuntimeError(too_large_message)
        return status, headers, await read_exactly(size)

    body = bytearray()
    if transfer_encodings:
        if headers["transfer-encoding"].lower() != "chunked":
            raise RuntimeError(invalid_message)
        while True:
            size_text = (await read_line())[:-2].partition(b";")[0].strip()
            if not re.fullmatch(rb"[0-9A-Fa-f]+", size_text):
                raise RuntimeError(invalid_message)
            size = int(size_text, 16)
            if not size:
                break
            if len(body) + size > max_body_bytes:
                raise RuntimeError(too_large_message)
            body.extend(await read_exactly(size))
            if await read_exactly(2) != b"\r\n":
                raise RuntimeError(invalid_message)
        while (trailer := await read_line()) != b"\r\n":
            if trailer[:1] in (b" ", b"\t") or b":" not in trailer:
                raise RuntimeError(invalid_message)
        return status, headers, bytes(body)

    while chunk := await asyncio.wait_for(reader.read(min(65_536, max_body_bytes + 1 - len(body))), remaining(deadline)):
        body.extend(chunk)
        if len(body) > max_body_bytes:
            raise RuntimeError(too_large_message)
    return status, headers, bytes(body)


async def wait_owned(awaitable, cancelled: asyncio.Event | None):
    if cancelled is None:
        return await awaitable
    owned = asyncio.ensure_future(awaitable)
    cancellation = asyncio.create_task(cancelled.wait())
    try:
        done, _ = await asyncio.wait((owned, cancellation), return_when=asyncio.FIRST_COMPLETED)
        if owned in done:
            return await owned
        raise InterruptedError("Operation aborted")
    except asyncio.CancelledError:
        if cancelled.is_set():
            raise InterruptedError("Operation aborted") from None
        raise
    finally:
        owned.cancel()
        cancellation.cancel()
        await asyncio.gather(owned, cancellation, return_exceptions=True)


async def close_writer(writer: asyncio.StreamWriter, deadline: float | None = None) -> None:
    writer.close()
    timeout = 1.0 if deadline is None else max(0.01, min(1.0, deadline - time.monotonic()))
    with suppress(OSError, asyncio.TimeoutError):
        await asyncio.wait_for(writer.wait_closed(), timeout)
