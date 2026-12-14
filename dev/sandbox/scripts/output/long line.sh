# One line far wider than the window: w wraps it.
i=1
while [ $i -le 60 ]; do printf 'segment-%02d ' "$i"; i=$((i + 1)); done
echo
echo "the end"
