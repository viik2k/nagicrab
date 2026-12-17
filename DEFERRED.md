# Deferred

- `tesira-ttp` over SSH: it speaks Telnet only. Newer firmware can have Telnet turned off, and SSH needs a crate, which ends tesira-ttp's no-dependencies rule. Add it behind a feature when a site needs it.
- `tesira-ttp` Telnet handling is checked against tesira-mock-server, which follows pre-5.1 firmware. Check it against a real unit, including 5.1 or later.
- Perfdata after long output lines (`line | more perfdata`): all perfdata goes on the first line. Spread it out if a plugin's first line outgrows what NRPE or Nagios will buffer.
- `-v` levels: everything logs at `-v`. Give `-vv` and `-vvv` content when a plugin has more to say.
