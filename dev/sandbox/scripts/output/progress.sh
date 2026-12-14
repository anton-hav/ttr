# A build with a progress bar drawn over itself with \r. Succeeds in a few seconds.
for step in lint compile bundle; do
    printf '\033[1m%s\033[0m\n' "$step"
    p=0
    while [ $p -le 100 ]; do
        filled=$((p / 5))
        bar=$(printf '%*s' "$filled" '' | tr ' ' '#')
        printf '\r  [%-20s] %3s%%' "$bar" "$p"
        p=$((p + 10))
        sleep 0.1
    done
    printf '\n'
done
printf '\033[32m✓ built\033[0m in sandbox (nothing written)\n'
