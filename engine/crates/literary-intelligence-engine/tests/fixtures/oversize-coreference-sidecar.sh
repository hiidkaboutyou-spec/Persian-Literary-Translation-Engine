#!/bin/sh
# The bounded-output test needs a deterministic, oversized stdout response.
printf '%4096s\n' x
