# NVMe disk

Driver for one NVMe controller with one namespace. It has one I/O queue pair and
one request at a time, and works by polling. It is a library: the kernel does not
use it yet, so Baryon OS cannot use an NVMe disk with this change alone.

The operations, results and errors are those of `virtio-core`, so that both disk
drivers have the same contract. There are no other dependencies, no allocation and
no `unsafe` outside `Mapped` in `src/mapped.rs`.

## Use

| Step | Functions |
|---|---|
| Start | `Device::start`, then `poll_start` until `true`; then `disk` and `identity` |
| Request | `submit` (or `prepare_operation` and `publish_prepared`), then `poll_into` |
| Power off | `begin_shutdown`, then `poll_shutdown` until `true` |
| Stop, and after any fault | `begin_reset`, then `poll_reset` until `true` |

No function waits. Each step gets the time in milliseconds and has a limit:

| Wait | Limit |
|---|---|
| Controller becomes ready, or stops | reported by the controller, from 0.5 s for each |
| One command | 30 s |
| Shutdown | twice the reported typical time, 5 to 60 s |

The older field for the first limit ends at 127.5 s; the newer one allows about 9 hours.
The kernel may give up earlier: it can begin a reset at any time.

Sectors at the interface always have 512 bytes. A disk with sectors of 4,096 bytes
reports `sector_bytes`, and a request that is not aligned to it is refused. A request
has at most 4,096 bytes and passes through the data page of the driver.

## Results

- `Success`: the request is done. After a flush, every write that completed before it
  is stored. A disk without a volatile cache stores a write when it completes, so its
  flush sends no command.
- `Operation::Identity` asks the disk again and returns its serial number, with zeros
  behind it. If the serial number, model, size, sector size, write protection or presence
  of a write cache differs from the start, the disk is closed. A replaced disk is not
  running, so it is closed too.
- `Io` or `Unsupported`: the controller refused or failed the request. After a failed
  write the sectors can hold old data, new data or a mixture.
- `Unknown`: a write or flush that may or may not have happened. The disk is closed.
  A failed flush is `Unknown` too: a later flush could succeed after data was lost.
  A flush after a new start does not show that earlier writes survived. The storage
  layer must remember those as uncertain, read them back or write them again, and flush.

A closed disk accepts nothing. Only a reset and a new `Device::start` open it again.

## Duties of the kernel

1. Turn on memory decoding, turn off INTx, MSI and MSI-X, map BAR0 uncached and pass
   its exact length.
2. Turn on bus mastering before `poll_start`. If firmware may have left the controller
   running, it can still use old queue addresses. In that case, first run a reset
   (`Device::start`, `begin_reset`, `poll_reset`) with bus mastering off.
3. Reserve `DMA_PAGES` pages of 4,096 bytes for the driver only. Before other use of
   the pages, `reset_acknowledged` must be `true` and bus mastering off. Without the
   acknowledgement, turn off bus mastering and keep the pages reserved until the
   computer restarts. A controller that failed before it was ready gives no sign that it
   stopped: `reset_acknowledged` then means only that the whole time limit has passed.
   When `Device::start` itself fails, it has written no register and no page.
4. Pass a monotonic clock in milliseconds.
5. Do not log `Identity`. The model and serial number are untrusted bytes, and the
   serial number identifies a computer.
6. After a fault, `begin_shutdown` refuses. Before the power goes off, reset and start
   the disk again, flush it and shut it down; otherwise data that is only in its cache
   can be lost. This does not make writes from before the fault certain.

## Untrusted controller

The driver bounds each reported value and checks each completion: phase, command,
queue and queue position. A completion that nobody asked for closes the disk
at the next request or shutdown.
Unsupported disks are refused: more than one namespace, metadata, protection
information, and sectors other than 512 or 4,096 bytes.

The checks have limits:

- A controller can write to all memory that bus mastering reaches. Only an IOMMU
  prevents that.
- A controller that reports success for data that it did not store is not detected.
- `Mapped` exists only on x86_64, because its barrier relies on the memory order of that
  processor. Another processor needs a stronger barrier first.

## Tests

```sh
cargo +1.100.0 test --locked -p nvme-driver
cargo +1.100.0 test --locked -p nvme-driver --test qemu -- --ignored
```

The first command runs the driver against a model of a controller, with faults, random
requests and power cuts. The second needs `qemu-system-x86_64` (or the program in
`NVME_TEST_QEMU`) and drives its emulated NVMe disk with synthetic images; in CI that
is the job `nvme-qemu` of `component-leaves.yml`. Neither shows behaviour in the kernel or on a physical disk.

## Sources

NVM Express Base Specification 2.4, NVM Command Set Specification 1.3 and NVMe over
PCIe Transport Specification 1.4, from <https://nvmexpress.org/specifications/>. The
section numbers are in the code. No code comes from another system.
