# A pretend frontend dev server: a banner, then a request log forever. Listens on nothing.
printf '\n  \033[1;32mVITE\033[0m \033[32mv0.0.0-sandbox\033[0m  ready in \033[1m312\033[0m ms\n\n'
printf '  \033[32m➜\033[0m  \033[1mLocal\033[0m:   \033[36mhttp://localhost:%s/\033[0m (not really)\n' "${PORT:-5173}"
printf '  \033[2m➜  running in %s\033[0m\n\n' "$(pwd)"
i=0
while :; do
    i=$((i + 1))
    case $((i % 7)) in
    0) printf '\033[2m%s\033[0m \033[33m[hmr]\033[0m update \033[2m/src/App.tsx\033[0m\n' "$(date +%T)" ;;
    3) printf '\033[2m%s\033[0m GET /assets/logo.svg \033[33m304\033[0m\n' "$(date +%T)" ;;
    *) printf '\033[2m%s\033[0m GET /api/items?page=%s \033[32m200\033[0m %sms\n' "$(date +%T)" "$i" $((i % 40 + 3)) ;;
    esac
    sleep 1
done
