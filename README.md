# Cadence (working name)

A private, lightweight web browser for Windows, written in Rust on the [Servo](https://servo.org) engine.

> **Status: planning.** There is no browser to download yet. Early versions will be experimental and will not have a sandbox, so don't use them for banking or important accounts.

## Goals

- **Safe:** run every website in its own locked-down process, and ship security fixes quickly.
- **Private:** block trackers, stop sites from sharing data about you, and collect nothing.
- **Fast:** load ordinary pages quickly by leaving out ads and trackers.

These are goals, not features that exist today. Each one will be claimed only once a test proves it.

## What it won't do

It won't make you anonymous. If your safety depends on anonymity, use [Tor Browser](https://www.torproject.org).

## Plan

Read the [build plan](docs/PLAN.md) for the decisions, the phases, the test each phase must pass, and the first ten tasks.

## License

[MPL-2.0](LICENSE)
