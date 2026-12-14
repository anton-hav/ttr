# include: common/setup
# A pretend API: compiles, says it listens, then logs; now and then a warning on stderr.
for crate in serde tokio axum sandbox-api; do
    printf '   \033[1;32mCompiling\033[0m %s v1.0.0\n' "$crate"
    sleep 0.4
done
printf '    \033[1;32mFinished\033[0m dev profile in 1.6s\n'
echo "$API_BANNER (since $STARTED_AT)"
printf 'INFO listening on 127.0.0.1:%s (not really) as %s\n' "${PORT:-8080}" "${APP_ENV:-unset}"
n=0
while :; do
    n=$((n + 1))
    if [ $((n % 5)) -eq 0 ]; then
        printf '\033[33mWARN\033[0m slow query: %sms\n' $((n * 37 % 900 + 100)) >&2
    else
        printf '\033[32mINFO\033[0m request %s handled\n' "$n"
    fi
    sleep 2
done
