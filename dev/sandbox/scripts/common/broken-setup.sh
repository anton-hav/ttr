# Fails on purpose: what includes it doesn't run.
echo "looking for a config that isn't there"
sleep 0.3
echo "no config: giving up" >&2
return 4
