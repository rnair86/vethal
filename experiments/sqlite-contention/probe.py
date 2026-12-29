"""Separate disk probe for the collisions diagnostic.

Runs as its own process and never imports or touches SQLite. Every 250 ms it
writes 4096 bytes to its own file and flushes it with os.fsync. Every second a
second thread records Windows physical-disk counters and the programs with the
largest I/O bytes per second.

All logged timestamps and durations use the process UTC clock (time.time_ns),
the same system clock used by the benchmark console epoch.
"""
import argparse
import csv
import ctypes
import os
import re
import threading
import time
from ctypes import wintypes
from pathlib import Path

WRITE_INTERVAL_NS = 250_000_000
IO_INTERVAL_NS = 1_000_000_000
BLOCK = (b"vethal-disk-probe-4k-" * 200)[:4096]
TOP_N = 5

pdh = ctypes.WinDLL("pdh", use_last_error=True)

PDH_FMT_DOUBLE = 0x00000200
PDH_FMT_NOCAP100 = 0x00008000
PDH_MORE_DATA = 0x800007D2
PDH_INSUFFICIENT_BUFFER = 0x800007D1


class PDH_FMT_COUNTERVALUE(ctypes.Structure):
    class _Value(ctypes.Union):
        _fields_ = [
            ("longValue", wintypes.LONG),
            ("doubleValue", ctypes.c_double),
            ("largeValue", ctypes.c_longlong),
            ("AnsiStringValue", ctypes.c_char_p),
            ("WideStringValue", ctypes.c_wchar_p),
        ]

    _anonymous_ = ("value",)
    _fields_ = [("CStatus", wintypes.DWORD), ("value", _Value)]


class PDH_FMT_COUNTERVALUE_ITEM_W(ctypes.Structure):
    _fields_ = [
        ("szName", wintypes.LPWSTR),
        ("FmtValue", PDH_FMT_COUNTERVALUE),
    ]


pdh.PdhOpenQueryW.argtypes = [
    wintypes.LPCWSTR,
    ctypes.c_void_p,
    ctypes.POINTER(ctypes.c_void_p),
]
pdh.PdhOpenQueryW.restype = wintypes.LONG
pdh.PdhAddEnglishCounterW.argtypes = [
    ctypes.c_void_p,
    wintypes.LPCWSTR,
    ctypes.c_void_p,
    ctypes.POINTER(ctypes.c_void_p),
]
pdh.PdhAddEnglishCounterW.restype = wintypes.LONG
pdh.PdhCollectQueryData.argtypes = [ctypes.c_void_p]
pdh.PdhCollectQueryData.restype = wintypes.LONG
pdh.PdhGetFormattedCounterValue.argtypes = [
    ctypes.c_void_p,
    wintypes.DWORD,
    ctypes.POINTER(wintypes.DWORD),
    ctypes.POINTER(PDH_FMT_COUNTERVALUE),
]
pdh.PdhGetFormattedCounterValue.restype = wintypes.LONG
pdh.PdhGetFormattedCounterArrayW.argtypes = [
    ctypes.c_void_p,
    wintypes.DWORD,
    ctypes.POINTER(wintypes.DWORD),
    ctypes.POINTER(wintypes.DWORD),
    ctypes.c_void_p,
]
pdh.PdhGetFormattedCounterArrayW.restype = wintypes.LONG
pdh.PdhCloseQuery.argtypes = [ctypes.c_void_p]
pdh.PdhCloseQuery.restype = wintypes.LONG


def pdh_code(status):
    return status & 0xFFFFFFFF


def check_pdh(status, what):
    if pdh_code(status) != 0:
        raise OSError(f"PDH {what} failed with status 0x{pdh_code(status):08X}")


class SystemCounters:
    def __init__(self, instance):
        self.query = ctypes.c_void_p()
        check_pdh(pdh.PdhOpenQueryW(None, None, ctypes.byref(self.query)), "open")
        self.disk_counters = []
        paths = [
            rf"\PhysicalDisk({instance})\% Disk Time",
            rf"\PhysicalDisk({instance})\Current Disk Queue Length",
            rf"\PhysicalDisk({instance})\Disk Read Bytes/sec",
            rf"\PhysicalDisk({instance})\Disk Write Bytes/sec",
            rf"\PhysicalDisk({instance})\Disk Transfers/sec",
        ]
        for path in paths:
            counter = self._add(path)
            self.disk_counters.append(counter)
        self.process_counter = self._add(r"\Process(*)\IO Data Bytes/sec")
        check_pdh(pdh.PdhCollectQueryData(self.query), "prime collect")

    def _add(self, path):
        counter = ctypes.c_void_p()
        check_pdh(
            pdh.PdhAddEnglishCounterW(
                self.query, path, None, ctypes.byref(counter)
            ),
            f"add {path}",
        )
        return counter

    def _disk_values(self):
        values = []
        for index, counter in enumerate(self.disk_counters):
            value = PDH_FMT_COUNTERVALUE()
            flags = PDH_FMT_DOUBLE
            if index == 0:
                flags |= PDH_FMT_NOCAP100
            check_pdh(
                pdh.PdhGetFormattedCounterValue(
                    counter, flags, None, ctypes.byref(value)
                ),
                f"format disk counter {index}",
            )
            values.append(value.doubleValue)
        return values

    def _process_array(self):
        size = wintypes.DWORD(0)
        count = wintypes.DWORD(0)
        status = pdh.PdhGetFormattedCounterArrayW(
            self.process_counter,
            PDH_FMT_DOUBLE,
            ctypes.byref(size),
            ctypes.byref(count),
            None,
        )
        if pdh_code(status) not in (0, PDH_MORE_DATA, PDH_INSUFFICIENT_BUFFER):
            check_pdh(status, "size process array")
        if size.value == 0 or count.value == 0:
            return []
        buffer = ctypes.create_string_buffer(size.value)
        status = pdh.PdhGetFormattedCounterArrayW(
            self.process_counter,
            PDH_FMT_DOUBLE,
            ctypes.byref(size),
            ctypes.byref(count),
            buffer,
        )
        if pdh_code(status) == PDH_MORE_DATA:
            return self._process_array()
        check_pdh(status, "format process array")
        items = ctypes.cast(
            buffer, ctypes.POINTER(PDH_FMT_COUNTERVALUE_ITEM_W)
        )
        return [items[i] for i in range(count.value)]

    def sample(self):
        check_pdh(pdh.PdhCollectQueryData(self.query), "collect")
        disk_values = self._disk_values()
        by_program = {}
        for item in self._process_array():
            status = item.FmtValue.CStatus
            if status not in (0, 1):
                continue
            name = item.szName or ""
            if name in ("_Total", "Idle"):
                continue
            name = re.sub(r"#\d+$", "", name)
            name = name.replace("\\", "/").split("/")[-1].strip()
            if not name:
                continue
            value = max(0.0, item.FmtValue.doubleValue)
            by_program[name] = by_program.get(name, 0.0) + value
        ranked = sorted(
            by_program.items(), key=lambda item: item[1], reverse=True
        )[:TOP_N]
        return disk_values, ranked

    def close(self):
        if self.query:
            pdh.PdhCloseQuery(self.query)
            self.query = None


def stopped(stop_file, stop_event):
    return stop_event.is_set() or (
        stop_file is not None and os.path.exists(stop_file)
    )


def sleep_until(due_ns, stop_file, stop_event):
    while True:
        if stopped(stop_file, stop_event):
            return False
        now = time.time_ns()
        if now >= due_ns:
            return True
        time.sleep(min((due_ns - now) / 1e9, 0.05))


def writer_loop(args, stop_event):
    header = [
        "cycle",
        "due_unix_ns",
        "start_unix_ns",
        "write_ns",
        "flush_ns",
        "total_ns",
    ]
    fd = os.open(
        args.probe_file,
        os.O_CREAT | os.O_WRONLY | getattr(os, "O_BINARY", 0),
        0o600,
    )
    try:
        with open(
            Path(args.out_dir) / "probe.csv",
            "w",
            newline="",
            encoding="utf-8",
        ) as handle:
            writer = csv.writer(handle)
            writer.writerow(header)
            handle.flush()
            t0 = time.time_ns()
            cycle = 0
            while not stopped(args.stop_file, stop_event):
                due = t0 + cycle * WRITE_INTERVAL_NS
                if not sleep_until(due, args.stop_file, stop_event):
                    break
                start = time.time_ns()
                os.lseek(fd, 0, os.SEEK_SET)
                written = os.write(fd, BLOCK)
                write_end = time.time_ns()
                if written != len(BLOCK):
                    raise OSError(f"short probe write: {written}")
                os.fsync(fd)
                flush_end = time.time_ns()
                writer.writerow(
                    [
                        cycle,
                        due,
                        start,
                        write_end - start,
                        flush_end - write_end,
                        flush_end - start,
                    ]
                )
                handle.flush()
                cycle += 1
                while t0 + cycle * WRITE_INTERVAL_NS <= flush_end:
                    cycle += 1
    finally:
        os.close(fd)


def monitor_loop(args, stop_event):
    header = [
        "sample",
        "interval_start_unix_ns",
        "time_unix_ns",
        "interval_ms",
        "disk_instance",
        "disk_pct_time",
        "disk_queue_length",
        "disk_read_bytes_per_sec",
        "disk_write_bytes_per_sec",
        "disk_transfers_per_sec",
    ]
    for rank in range(1, TOP_N + 1):
        header.extend([f"top{rank}_name", f"top{rank}_io_bytes_per_sec"])
    counters = SystemCounters(args.disk_instance)
    try:
        with open(
            Path(args.out_dir) / "io.csv",
            "w",
            newline="",
            encoding="utf-8",
        ) as handle:
            writer = csv.writer(handle)
            writer.writerow(header)
            handle.flush()
            baseline = time.time_ns()
            interval_start = baseline
            sample = 0
            next_due = baseline + IO_INTERVAL_NS
            while not stopped(args.stop_file, stop_event):
                if not sleep_until(next_due, args.stop_file, stop_event):
                    break
                sample_time = time.time_ns()
                disk_values, ranked = counters.sample()
                row = [
                    sample,
                    interval_start,
                    sample_time,
                    round((sample_time - interval_start) / 1e6, 3),
                    args.disk_instance,
                ]
                row.extend(round(v, 3) for v in disk_values)
                for name, value in ranked:
                    row.extend([name, round(value, 3)])
                while len(row) < 10 + TOP_N * 2:
                    row.extend(["", ""])
                writer.writerow(row)
                handle.flush()
                sample += 1
                interval_start = sample_time
                next_due += IO_INTERVAL_NS
                while next_due <= time.time_ns():
                    next_due += IO_INTERVAL_NS
    finally:
        counters.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", required=True)
    parser.add_argument("--probe-file", required=True)
    parser.add_argument("--stop-file", required=True)
    parser.add_argument("--disk-instance", default="2 D:")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    if os.path.exists(args.stop_file):
        os.remove(args.stop_file)
    if os.path.exists(args.probe_file):
        os.remove(args.probe_file)

    stop_event = threading.Event()
    errors = []

    def run(target):
        try:
            target(args, stop_event)
        except BaseException as error:
            errors.append(error)
            stop_event.set()

    writer = threading.Thread(target=run, args=(writer_loop,))
    monitor = threading.Thread(target=run, args=(monitor_loop,))
    writer.start()
    monitor.start()
    try:
        while not stop_event.is_set() and not os.path.exists(
            args.stop_file
        ):
            time.sleep(0.1)
        stop_event.set()
    except KeyboardInterrupt:
        stop_event.set()
    writer.join()
    monitor.join()
    if errors:
        raise errors[0]


if __name__ == "__main__":
    main()
