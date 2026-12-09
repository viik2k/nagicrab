# Deferred

- `-t` timeout flag: check_dummy does no I/O. Add it with the first plugin that talks to a device.
- `-v` verbosity: there is nothing to log yet.
- Multi-line long output (extra lines after the first): no plugin needs it yet.
- `check_tesira_level`: blocked on a future `tesira-ttp` crate.
- `:10` (empty start) is rejected. monitoring-plugins reads it as `0:10`; accept it if a real config uses it.
- Empty perfdata labels (`=5`) are accepted. The spec only bans `=`; reject them when a plugin could produce one.
- `Metric` doesn't reject NaN or inf values. Guard it when a device plugin can read one.
- `|` and newlines in summaries, labels or panic messages aren't escaped, so Nagios would split on them. Escape them once a plugin puts device-supplied text there.
- clap sits in the package's `[dependencies]`, so any crate that depends on nagicrab also compiles it, even though the library never uses it. Make it an optional feature with `required-features` on the binary, or move check_dummy to its own crate, if a consumer doesn't use clap.
