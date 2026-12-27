#!/usr/bin/env python3
"""Submit exactly once, then poll the same Apple notarization request.

A temporary runner network failure after upload must not discard a successful
submission. Only Apple's Accepted status, for our exact submission ID, permits
stapling. No credentials are printed and no validation is disabled.
"""
import json
import os
import re
import subprocess
import sys
import time
import uuid


class NotaryError(RuntimeError):
    pass


class TransientNotaryError(NotaryError):
    pass


def transient(stderr):
    return bool(re.search(
        r"NSURLErrorDomain\s+Code=-(?:1001|1003|1004|1005|1006|1009)\b"
        r"|statusCode:\s*(?:429|500|502|503|504)\b", stderr
    ))


def call(arguments, auth, timeout):
    try:
        result = subprocess.run(
            ["xcrun", "notarytool", *arguments, *auth, "--output-format", "json"],
            capture_output=True, text=True, timeout=timeout, check=False,
        )
    except subprocess.TimeoutExpired:
        # Avoid printing the exception: its command contains credentials.
        raise TransientNotaryError("notarytool request timed out") from None
    except OSError:
        raise NotaryError("could not execute notarytool") from None
    if result.returncode:
        if transient(result.stderr):
            raise TransientNotaryError("temporary notarization network error")
        raise NotaryError(f"notarytool failed with exit status {result.returncode}")
    try:
        response = json.loads(result.stdout)
        if not isinstance(response, dict):
            raise ValueError()
        return response
    except (ValueError, TypeError):
        raise NotaryError("notarytool did not return a JSON object") from None


def submission_id(response):
    try:
        return str(uuid.UUID(response["id"]))
    except (ValueError, TypeError, KeyError, AttributeError):
        raise NotaryError("notarytool did not return a valid submission ID") from None


def notarize(archive, request, *, wait_seconds=1800, clock=time.monotonic,
              sleep=time.sleep):
    # If upload itself fails, stop; do not create repeated ambiguous submissions.
    sid = submission_id(request(["submit", archive, "--no-wait"], 1200))
    print(f"Apple notarization submission: {sid}", flush=True)
    deadline = clock() + wait_seconds
    consecutive_errors = 0
    while True:
        remaining = deadline - clock()
        if remaining <= 0:
            break
        try:
            status = request(["info", sid], min(60, remaining))
        except TransientNotaryError:
            consecutive_errors += 1
            if consecutive_errors >= 6:
                raise NotaryError(f"Notary network unavailable after retries: {sid}") from None
            print(f"Temporary network failure; retrying the same submission ({consecutive_errors}/5)", flush=True)
            sleep(min(15 * consecutive_errors, max(0, deadline - clock())))
            continue
        consecutive_errors = 0
        if submission_id(status) != sid:
            raise NotaryError("Notary returned the wrong submission ID")
        state = status.get("status")
        if state == "Accepted":
            print(f"Apple notarization accepted: {sid}", flush=True)
            return sid
        if state in ("Invalid", "Rejected"):
            raise NotaryError(f"Apple notarization {state}: {sid}")
        if state != "In Progress":
            raise NotaryError(f"Unexpected notarization status for {sid}")
        sleep(min(15, max(0, deadline - clock())))
    raise NotaryError(f"Timed out waiting for notarization: {sid}")


def main():
    if len(sys.argv) != 2:
        raise NotaryError("Usage: notary-submit.py <signed archive>")
    auth = []
    for flag, key in [("--apple-id", "APPLE_ID"), ("--team-id", "APPLE_TEAM_ID"),
                      ("--password", "APPLE_APP_SPECIFIC_PASSWORD")]:
        value = os.environ.get(key)
        if not value:
            raise NotaryError(f"Missing {key}")
        auth += [flag, value]
    notarize(sys.argv[1], lambda args, timeout: call(args, auth, timeout))


if __name__ == "__main__":
    try:
        main()
    except NotaryError as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
