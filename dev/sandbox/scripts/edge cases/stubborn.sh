# Ignores the polite stop: after stop_timeout_secs (5) ttr kills it.
trap 'echo "got SIGTERM, ignoring it"' TERM
echo "running; s won't stop me at once (a second s does)"
while :; do sleep 1; done
