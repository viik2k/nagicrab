# nagicrab

A small Rust library for writing Nagios plugins. It parses threshold ranges, evaluates a value to a status, formats perfdata and prints the plugin output. A timeout, `-v` logging and a panic hook keep a plugin's output and exit code honest when things go wrong. The library has no dependencies. clap only comes in through the default `cli` feature. To use the library without it, depend on `nagicrab = { path = "…", default-features = false }`.

The repository is a Cargo workspace:

- `nagicrab`, the library.
- [`tesira-ttp`](tesira-ttp/src/lib.rs), a client for the Biamp Tesira Text Protocol over Telnet. It has no dependencies either.
- `check_dummy` checks a value given on the command line. Its source, [src/bin/check_dummy.rs](src/bin/check_dummy.rs), is the smallest plugin to start from.
- `check_tesira_level` checks a level on a Tesira. Its source, [src/bin/check_tesira_level.rs](src/bin/check_tesira_level.rs), is the example for a plugin that talks to a device: timeout, `-v`, and device errors mapped to states.

## Build

```sh
cargo build --release --target x86_64-unknown-linux-musl
```

This produces static binaries in `target/x86_64-unknown-linux-musl/release/`. They have no runtime dependencies, so you can copy them straight to the Nagios host. To get the target, run `rustup target add x86_64-unknown-linux-musl` once.

## Usage

```console
$ check_dummy --value -40 -w -30:-5 -c -50:0 --label "Room 1 Mic" --uom dB
WARNING: Room 1 Mic is -40dB | 'Room 1 Mic'=-40dB;-30:-5;-50:0
$ echo $?
1
```

Threshold ranges use the Nagios `[@]start:end` format. Endpoints are inclusive. `~` means negative infinity, an empty start means 0 and an empty end means positive infinity. A leading `@` alerts when the value is inside the range. Negative values work as-is (`-w -30:-5`). Bad input, including usage errors, exits 3 (UNKNOWN), never 2.

### check_tesira_level

```console
$ check_tesira_level -H 10.20.1.50 -i "Room 1 Mic" -w -50:-5 -c -60:0
OK: Room 1 Mic is -40dB | 'Room 1 Mic'=-40dB;-50:-5;-60:0
```

It sends `"Room 1 Mic" get level 1` over Telnet, so it works with any block that has a level: a level control's fader, an audio meter, an input. `--channel` picks the channel (0 for a ganged block), `-p` the port (default 23) and `--label` the perfdata label (default: the instance tag).

| Outcome | State |
| --- | --- |
| A level was read | OK, WARNING or CRITICAL from `-w` and `-c` |
| Connection refused or dropped, name lookup failed, `-CANNOT_DELIVER` | CRITICAL |
| No answer within `-t` seconds (default 10) | CRITICAL, or the state after a colon: `-t 10:UNKNOWN` |
| `-ERR` (unknown instance tag, no level on the block, channel out of range), bad arguments | UNKNOWN |

A failing device is CRITICAL because the plugin guidelines keep UNKNOWN for bad input and faults in the plugin itself.

`-v` logs each step to stderr. Stdout only ever carries the result line, so `-v` can't break what Nagios reads.

To try it without hardware, run [tesira-mock-server](https://github.com/viik2k/tesira-mock-server) and point `-H` and `-p` at it. Its `MOCK` block can make the device hang, refuse commands or go offline.

## Output

A plugin built on the library prints exactly one result:

- `report` prints `STATUS: summary | perfdata` and returns the exit code to match. `report_long` adds long output lines after it, which Nagios shows in the service details.
- When `Timeout::start`'s clock runs out, or the plugin panics, the library prints the result instead and exits. Whichever result gets out first wins, and the exit code always matches it.
- Nagios splits plugin output at `|` and at line breaks. In the summary, perfdata labels and units, `|` becomes `/` and line breaks become spaces. In long output lines, only `|` is replaced.
- A NaN or infinite perfdata value prints as `U`, which the perfdata format defines as "could not be determined". `Status::evaluate` returns UNKNOWN for it.

## Nagios command

```text
define command {
    command_name    check_dummy
    command_line    $USER1$/check_dummy --value $ARG1$ -w $ARG2$ -c $ARG3$
}

define command {
    command_name    check_tesira_level
    command_line    $USER1$/check_tesira_level -H $HOSTADDRESS$ -i "$ARG1$" -w $ARG2$ -c $ARG3$
}
```

In a service definition, `check_command check_dummy!-40!-30:-5!-50:0` passes -40 as the value, -30:-5 as the warning range and -50:0 as the critical range. `check_command check_tesira_level!Room 1 Mic!-50:-5!-60:0` checks channel 1 of the block tagged `Room 1 Mic` on the service's host.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this crate by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
