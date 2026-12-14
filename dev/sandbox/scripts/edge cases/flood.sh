# 50000 lines as fast as possible: more than max_lines keeps, so the oldest go.
i=1
while [ $i -le 50000 ]; do
    echo "line $i of 50000"
    i=$((i + 1))
done
