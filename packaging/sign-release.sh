#!/bin/bash
# Signs a release, so that PawPal can tell its updates are real (see src/data/updater.rs):
#   UPDATE_SIGNING_KEY="$(cat key.pem)" packaging/sign-release.sh <folder with the files to release>
# Adds SHA256SUMS and SHA256SUMS.sig to the folder. Needs OpenSSL 3; the release workflow runs it.
set -euo pipefail
public="$(cd "$(dirname "$0")" && pwd)/update-key.der"
cd "$1"
rm -f SHA256SUMS SHA256SUMS.sig
sums=$(sha256sum -- *)
printf '%s\n' "$sums" > SHA256SUMS

key=$(mktemp)
trap 'rm -f "$key"' EXIT
printf '%s\n' "${UPDATE_SIGNING_KEY:?The signing key is missing}" > "$key"
openssl pkeyutl -sign -rawin -inkey "$key" -in SHA256SUMS -out SHA256SUMS.sig

# Every PawPal out there checks with this public key: with another one, none of them could update.
openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$public" -in SHA256SUMS -sigfile SHA256SUMS.sig
