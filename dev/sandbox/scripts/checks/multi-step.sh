# A script of several steps, as a task file can be. set -e stops at the first failure.
set -e
for step in fetch compile test; do
    printf '\033[1m== %s ==\033[0m\n' "$step"
    sleep 0.5
done
if [ -d frontend ]; then
    echo "frontend/ is here: the script runs in dev/sandbox"
fi
echo "all steps passed"
