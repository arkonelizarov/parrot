# Opens the new Parrot once the old one has quit, and makes sure that it runs.
# Arguments: the old one's process, Parrot.app, the program that opens it, and what
# to pass to that program.
old=$1 app=$2 opener=$3
shift 3

# Parrot itself, not one of its processes that only work for another program: the one
# that transcribes, and the one that Claude starts.
runs() {
  /bin/ps -xww -o command= | PROGRAM="$app/Contents/MacOS/" /usr/bin/awk '
    index($0, ENVIRON["PROGRAM"]) == 1 && !/ --(transcribe-worker|mcp)( |$)/ { found = 1 }
    END { exit !found }'
}

tries=300
while kill -0 "$old" 2>/dev/null; do
  tries=$((tries - 1))
  # It didn't quit, so there is still a Parrot.
  [ $tries -gt 0 ] || exit 1
  sleep 0.1
done

# For about a second macOS may think that the old one still runs. It then opens
# nothing and reports no error.
for _ in 1 2 3 4 5; do
  runs || "$opener" "$@"
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if runs; then
      # One that quits right away doesn't count.
      sleep 2
      runs && exit 0
      break
    fi
    sleep 0.5
  done
done
exit 1
