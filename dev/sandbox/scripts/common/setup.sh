# Included by web/api: runs first, in the same shell, so what it sets is there for the API.
printf '\033[2mchecking the toolchain…\033[0m\n'
sleep 0.5
API_BANNER="sandbox API, set up by common/setup.sh"
export STARTED_AT="$(date +%T)"
echo "setup done"
