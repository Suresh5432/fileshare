#!/usr/bin/env python3
"""Compare two samples of the server's /metrics and fail on what ALERTS.md pages for.

    check-server-metrics.py <previous sample or a missing file> <current sample>

Fails (exit 1) when, since the previous sample, readiness failures went up or
more than 1% of responses were 5xx (and at least 3 were, so one stray error on a
quiet server is not an alert). With no previous sample, or after a restart reset
the counters, it only reports the current numbers.
"""

import sys

MIN_5XX = 3
MAX_5XX_SHARE = 0.01


def read(path):
    """The sample's counters by name with labels, or None if there is no file."""
    try:
        text = open(path, encoding="utf-8").read()
    except FileNotFoundError:
        return None
    sample = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        name, _, value = line.rpartition(" ")
        try:
            sample[name] = float(value)
        except ValueError:
            raise SystemExit(f"not a metrics line: {line!r}")
    return sample


def problems(previous, current):
    """What to alert on, as sentences; empty when all is well."""
    responses = [name for name in current if name.startswith("sharely_http_responses_total")]
    if not responses or "sharely_readiness_failures_total" not in current:
        return ["the sample has no response or readiness counters"]
    if previous is None:
        return []
    names = responses + ["sharely_readiness_failures_total"]
    delta = {name: current[name] - previous.get(name, 0) for name in names}
    if any(change < 0 for change in delta.values()):
        # The server restarted and its counters began again.
        return []
    found = []
    failures = delta["sharely_readiness_failures_total"]
    if failures > 0:
        found.append(f"readiness failed {failures:.0f} times since the last check")
    total = sum(delta[name] for name in responses)
    errors = sum(delta[name] for name in responses if 'class="5xx"' in name)
    if errors >= MIN_5XX and errors > total * MAX_5XX_SHARE:
        found.append(f"{errors:.0f} of {total:.0f} responses since the last check were 5xx")
    return found


def main(argv):
    if len(argv) != 3:
        raise SystemExit(__doc__)
    current = read(argv[2])
    if current is None:
        raise SystemExit(f"no current sample at {argv[2]}")
    found = problems(read(argv[1]), current)
    for name in sorted(current):
        print(f"{name} {current[name]:.0f}")
    for problem in found:
        print(f"ALERT: {problem}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
