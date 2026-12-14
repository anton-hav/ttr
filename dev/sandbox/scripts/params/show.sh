# env: LEVEL=script
# env: FROM_SCRIPT=yes
# Shows where it runs and which level set each variable.
echo "pwd:         $(pwd)"
echo "LEVEL:       $LEVEL"
echo "FROM_SCRIPT: $FROM_SCRIPT"
echo "FROM_COLL:   ${FROM_COLL:-<not set>}"
echo "FROM_ITEM:   ${FROM_ITEM:-<not set>}"
