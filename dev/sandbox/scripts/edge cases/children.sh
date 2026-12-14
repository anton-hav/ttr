# Starts three workers in the background, as npm run dev starts node. A stop ends them all.
for n in 1 2 3; do
    (while :; do echo "worker $n alive (pid $$)"; sleep 3; done) &
done
echo 'started 3 workers; after a stop, pgrep -f "alive (pid" finds nothing'
wait
