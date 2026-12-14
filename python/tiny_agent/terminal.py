import asyncio
import base64
import hashlib
import os
import re
import select
import shutil
import sys
import termios
import time
import tty
import unicodedata
from typing import Awaitable, Callable

from .agent import Agent


def program_resume_report(token: str, pid: int, at: int, argv: list[str] | None = None) -> str:
    record = "argv=" + ",".join(base64.b64encode(arg.encode()).decode() for arg in argv) if argv is not None else "clear=1"
    body = f"pid={pid}:time={at}:{record}"
    return f"\x1b]7577;{body}:mac={hashlib.sha256(f'{body}:{token}'.encode()).hexdigest()}\x1b\\"


def complete_utf8(data: bytearray) -> bool:
    if not data:
        return False
    first = data[0]
    if first < 0x80:
        return True
    if 0xC2 <= first <= 0xDF:
        needed = 2
    elif 0xE0 <= first <= 0xEF:
        needed = 3
    elif 0xF0 <= first <= 0xF4:
        needed = 4
    else:
        return True
    return len(data) >= needed and all(0x80 <= byte <= 0xBF for byte in data[1:needed])


class Terminal:
    def __init__(self):
        self.fd = sys.stdin.fileno()
        self.tty = sys.stdin.isatty()
        self.old = termios.tcgetattr(self.fd) if self.tty else None

    def escape_sequence(self) -> bytes | None:
        ready, _, _ = select.select([self.fd], [], [], 0.02)
        if not ready:
            return b""
        char = os.read(self.fd, 1)
        if char not in (b"[", b"O"):
            return None
        while True:
            ready, _, _ = select.select([self.fd], [], [], 0.02)
            if not ready:
                return None
            char = os.read(self.fd, 1)
            if b"@" <= char <= b"~":
                return char

    @staticmethod
    def display_position(text: str | list[str], columns: int) -> tuple[int, int]:
        offset = 0
        for char in text:
            cell = 0 if unicodedata.combining(char) or unicodedata.category(char) in ("Cf", "Me") else 2 if unicodedata.east_asian_width(char) in ("W", "F") else 1
            if cell == 2 and offset % columns == columns - 1:
                offset += 1
            offset += cell
        return divmod(offset, columns)

    def redraw(self, prompt: str, line: list[str], cursor: int, old_row: int) -> int:
        columns = shutil.get_terminal_size((80, 24)).columns
        clean_prompt = re.sub(r"\x1b\[[0-?]*[ -/]*[@-~]", "", prompt)
        if old_row:
            print(f"\x1b[{old_row}A", end="")
        print(f"\r\x1b[J{prompt}{''.join(line)}", end="")
        end_row, end_column = self.display_position(clean_prompt + "".join(line), columns)
        target_row, target_column = self.display_position(clean_prompt + "".join(line[:cursor]), columns)
        if end_column == 0:
            print(" ", end="")
        if end_row > target_row:
            print(f"\x1b[{end_row - target_row}A", end="")
        print(f"\r\x1b[{target_column}C" if target_column else "\r", end="", flush=True)
        return target_row

    def __enter__(self):
        if self.tty:
            tty.setraw(self.fd)
            current = termios.tcgetattr(self.fd)
            current[1] |= termios.OPOST | termios.ONLCR
            termios.tcsetattr(self.fd, termios.TCSANOW, current)
        return self

    def __exit__(self, *_):
        if self.old:
            termios.tcsetattr(self.fd, termios.TCSADRAIN, self.old)

    def readline(self, prompt: str) -> str:
        if not self.tty:
            return input(prompt).strip()
        print(prompt, end="", flush=True)
        line: list[str] = []
        cursor = row = 0
        pending = bytearray()
        while True:
            char = os.read(self.fd, 1)
            if char == b"\x03":
                raise KeyboardInterrupt
            if char == b"\x1b":
                key = self.escape_sequence()
                if key == b"D" and cursor:
                    cursor -= 1
                    while cursor and (unicodedata.combining(line[cursor]) or unicodedata.category(line[cursor]) in ("Cf", "Me")):
                        cursor -= 1
                    row = self.redraw(prompt, line, cursor, row)
                elif key == b"C" and cursor < len(line):
                    cursor += 1
                    while cursor < len(line) and (unicodedata.combining(line[cursor]) or unicodedata.category(line[cursor]) in ("Cf", "Me")):
                        cursor += 1
                    row = self.redraw(prompt, line, cursor, row)
                continue
            if char in (b"\r", b"\n"):
                print()
                return "".join(line).strip()
            if char in (b"\x08", b"\x7f"):
                if cursor:
                    start = cursor - 1
                    while start and (unicodedata.combining(line[start]) or unicodedata.category(line[start]) in ("Cf", "Me")):
                        start -= 1
                    del line[start:cursor]
                    cursor = start
                    row = self.redraw(prompt, line, cursor, row)
                continue
            if char >= b" ":
                pending += char
                if not complete_utf8(pending):
                    continue
                text = pending.decode(errors="replace")
                line[cursor:cursor] = text
                cursor += len(text)
                pending.clear()
                row = self.redraw(prompt, line, cursor, row)

    def report_status(self, state: str) -> None:
        if self.tty:
            print(f"\x1b]7501;state={state}:app=tiny-agent\x1b\\", end="", flush=True)

    def report_resume(self, token: str | None, argv: list[str] | None = None) -> None:
        if self.tty and token:
            print(program_resume_report(token, os.getpid(), int(time.time()), argv), end="", flush=True)

    async def run(self, agent: Agent, operation: Callable[[], Awaitable[str]]) -> str:
        task = asyncio.create_task(operation())
        if not self.tty:
            return await task
        self.report_status("working")
        aborted = False
        while not task.done():
            await asyncio.sleep(0.05)
            ready, _, _ = select.select([self.fd], [], [], 0)
            if not ready:
                continue
            char = os.read(self.fd, 1)
            if char == b"\x1b" and self.escape_sequence() == b"":
                print("\n\x1b[33mAborting...\x1b[0m")
                aborted = True
                agent.abort()
            if char == b"\x03":
                agent.abort()
                await asyncio.gather(task, return_exceptions=True)
                raise KeyboardInterrupt
        try:
            answer = await task
        except BaseException:
            self.report_status("error")
            raise
        self.report_status("idle" if aborted else "done")
        return answer
