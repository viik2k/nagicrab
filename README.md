# nagicrab

A small Rust library for writing Nagios plugins. It parses threshold ranges, evaluates a value to a status, formats perfdata and prints the one-line plugin output. The library has no dependencies. clap only comes in through the default `cli` feature, which builds `check_dummy`. To use the library without it, depend on `nagicrab = { path = "…", default-features = false }`.

`check_dummy` is a test plugin built on it. Its source, [src/bin/check_dummy.rs](src/bin/check_dummy.rs), is a complete example to start a new plugin from.

## Build

```sh
cargo build --release --target x86_64-unknown-linux-musl
```

This produces a static binary at `target/x86_64-unknown-linux-musl/release/check_dummy`. It has no runtime dependencies, so you can copy it straight to the Nagios host. To get the target, run `rustup target add x86_64-unknown-linux-musl` once.

## Usage

```console
$ check_dummy --value -40 -w -30:-5 -c -50:0 --label "Room 1 Mic" --uom dB
WARNING: Room 1 Mic is -40dB | 'Room 1 Mic'=-40dB;-30:-5;-50:0
$ echo $?
1
```

Threshold ranges use the Nagios `[@]start:end` format. Endpoints are inclusive. `~` means negative infinity, and an empty end means positive infinity. A leading `@` alerts when the value is inside the range. Negative values work as-is (`-w -30:-5`). Bad input, including usage errors, exits 3 (UNKNOWN), never 2.

## Nagios command

```text
define command {
    command_name    check_dummy
    command_line    $USER1$/check_dummy --value $ARG1$ -w $ARG2$ -c $ARG3$
}
```

In a service definition, `check_command check_dummy!-40!-30:-5!-50:0` passes -40 as the value, -30:-5 as the warning range and -50:0 as the critical range.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this crate by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
