# log-rotate

A small, single-binary log rotator in Rust. Size- or time-based rotation,
gzip compression of old copies, retention pruning, and a `--dry-run` mode
so you can see exactly what it will do before it does it.

![Screenshot](assets/screenshot.png)

## Why

`logrotate(8)` is excellent but heavy: a whole config DSL, per-service
files under `/etc/logrotate.d/`, state file, helper scripts. Sometimes
all you want from cron is:

> If `/var/log/myapp.log` is bigger than 10 MB, rotate it, gzip it, keep
> the last 5, and shut up.

That's what this does. One binary, no config file, a handful of flags.

## Install

```sh
# Local build (requires Rust 1.90+)
cargo build --release
./target/release/log-rotate --help

# Or via Docker
docker build -t log-rotate .
docker run --rm log-rotate --help
```

## Usage

```sh
# Rotate /var/log/app.log if it's larger than 10 MB, keep 5 copies.
log-rotate --max-size 10M --keep 5 /var/log/app.log

# Rotate if the file is older than 7 days.
log-rotate --max-age 7d /var/log/app.log

# Either trigger (logrotate-compatible OR).
log-rotate --max-size 100M --max-age 1w /var/log/app.log

# Show the plan without touching anything.
log-rotate --max-size 10M --dry-run /var/log/app.log

# Force a rotation regardless of thresholds — handy from a cron job
# that always wants a daily copy.
log-rotate --force --keep 7 /var/log/app.log

# From a monitoring script: exit 3 when nothing was done.
log-rotate --max-size 10M --exit-on-noop /var/log/app.log
```

## Rotation model

Same as every Unix log rotator since the 80s:

```
log        → log.1.gz
log.1.gz   → log.2.gz
log.2.gz   → log.3.gz
log.N.gz   → deleted (if N > --keep)
```

The live file is `rename(2)`'d out of the way, gzipped in place, and a
fresh empty `log` is created. Readers that held the file open keep
writing to the old inode until they reopen, which is how `logrotate`
has always done it too.

## Flags

| Flag             | Meaning                                                |
|------------------|--------------------------------------------------------|
| `--max-size`     | Rotate when the log exceeds this size. `10M`, `500K`, `2G`, or plain bytes. |
| `--max-age`      | Rotate when the log is older than this. `30m`, `2h`, `7d`, `1w`. |
| `--keep`         | Maximum rotated copies to retain. Default `5`.         |
| `--dry-run`      | Print the plan to stderr, touch nothing.               |
| `--force`        | Rotate regardless of thresholds.                       |
| `--exit-on-noop` | Exit `3` instead of `0` when no action was taken.      |

## Exit codes

| Code | Meaning                                           |
|------|---------------------------------------------------|
| `0`  | Rotation performed (or nothing needed, default). |
| `2`  | Bad arguments, bad file, IO error.                |
| `3`  | No-op under `--exit-on-noop`.                     |

## Docker

```sh
docker run --rm -v /var/log:/var/log log-rotate \
  --max-size 10M --keep 5 /var/log/myapp.log
```

The runtime image is based on `alpine:3.20` and runs as a non-root user.
Binary is under 700 KB stripped.

## Design

The crate is split so all the interesting logic is pure and testable:

```
src/
  cli.rs          # clap derive, flag surface
  size.rs         # parse "10M" → u64 bytes
  duration.rs     # parse "7d"  → u64 seconds
  plan.rs         # should_rotate / rotate_plan / prune_plan (no fs)
  main.rs         # the one place bytes actually move
```

`plan.rs` operates on metadata (`u64` sizes, `Vec<u32>` indices) and
returns a `Vec<Action>`. `main.rs` executes that vector. This means
every interesting decision — "should we rotate?", "which generations
to bump?", "what to delete?" — can be tested as a plain function call
without a single `tempfile`.

See [`src/plan.rs`](src/plan.rs) and [`tests/integration.rs`](tests/integration.rs)
for the full test suite (46 tests: 26 pure unit + 4 on the main-side
helpers + 16 end-to-end via `assert_cmd`).

## License

MIT

<!-- sen-publish:links -->
## Links

- 📝 dev.to: https://dev.to/sendotltd/a-600-line-rust-log-rotator-or-what-logrotate-would-look-like-if-it-had-no-config-file-1jp9
<!-- /sen-publish:links -->
