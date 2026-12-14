# Counts down from 10 and succeeds.
n=10
while [ $n -gt 0 ]; do echo "$n…"; n=$((n - 1)); sleep 1; done
echo "liftoff"
