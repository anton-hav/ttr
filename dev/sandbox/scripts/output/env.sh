# Where it runs and the environment it got from the task.
echo "pwd:      $(pwd)"
echo "GREETING: ${GREETING:-<not set>}"
echo "PORT:     ${PORT:-<not set>}"
echo "FORCE_COLOR=${FORCE_COLOR:-<not set>} CLICOLOR_FORCE=${CLICOLOR_FORCE:-<not set>}"
