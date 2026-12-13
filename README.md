# phone-boost

Honest performance + battery tool for Android via Termux. No root, no fake
"RAM booster" claims — killing apps makes Android slower, not faster.

## Commands

- `phone-boost status` — battery level/temp/health, RAM, storage pressure, load, uptime
- `phone-boost hogs` — top memory processes + biggest app cache dirs
- `phone-boost clean` — dry-run cache cleanup; `clean --apply` deletes app cache
- `phone-boost watch <minutes>` — measure battery drain rate (%/hour)
- `phone-boost tips` — OxygenOS settings that actually save battery

## Install (Termux)

```bash
pkg install -y rust git
git clone https://github.com/Devadi321/phone-boost
cd phone-boost && cargo build --release
./target/release/phone-boost status
```

Battery level needs `/sys/class/power_supply/battery` readable or Termux:API.
