# Fails: some output, an error on stderr, exit code 2.
echo "running 12 tests"
for i in 1 2 3 4 5; do
    printf 'test case_%s ... \033[32mok\033[0m\n' "$i"
    sleep 0.2
done
printf 'test case_6 ... \033[31mFAILED\033[0m\n'
printf '\033[1;31merror\033[0m: assertion failed: left == right (2 != 3) at src/lib.rs:42\n' >&2
exit 2
