# Deferred

- `:10` (empty start) is rejected. monitoring-plugins reads it as `0:10`; accept it if a real config uses it.
- Empty perfdata labels (`=5`) are accepted. The spec only bans `=`; reject them when a plugin could produce one.
- `Metric` doesn't reject NaN or inf values. Guard it when a device plugin can read one.
