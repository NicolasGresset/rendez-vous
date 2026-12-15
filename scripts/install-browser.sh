#!/usr/bin/env bash
# Installs one Playwright browser and its system libraries on GitHub's machines (.github/workflows/ci.yml). The download of
# the packages sometimes hangs (2026-12-14 and 15): it is then cut and started again, rather than by hand. 150 s an attempt:
# WebKit took up to 92 s without hanging.
#
#   scripts/install-browser.sh firefox|chromium|webkit
set -uo pipefail

for attempt in 1 2 3; do
    timeout "${ATTEMPT_SECONDS:-150}" npx playwright install --with-deps --only-shell "$1" && exit 0
    echo "attempt $attempt failed or took too long" >&2
    # apt runs as root, so timeout cannot stop it; what it had begun to install is finished before the next attempt
    sudo pkill -x apt-get
    sleep 2
    sudo dpkg --configure -a
done
exit 1
