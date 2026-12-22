#!/usr/bin/env python3
"""CI (smoke-native.sh): run an installer on a terminal and answer its
questions, as a trader does.

    on-terminal.py <answers> -- <command> [arguments]

<answers> has one line for each question: a part of its text, a tab, and
the answer to type. What the command prints goes to standard output; the
exit code is the command's. A question no line answers would wait for ever,
so ten minutes without output end the run with exit code 124.
"""

import os
import pty
import select
import sys


def main() -> int:
    split = sys.argv.index("--")
    with open(sys.argv[1], encoding="utf-8") as f:
        answers = [line.rstrip("\n").split("\t") for line in f if line.strip()]
    command = sys.argv[split + 1 :]
    pid, terminal = pty.fork()
    if pid == 0:
        os.execvp(command[0], command)
    waiting = ""  # the output since the last answer
    while True:
        if not select.select([terminal], [], [], 600)[0]:
            print("\n::error::No output for ten minutes. The last of it: " + waiting[-300:])
            return 124
        try:
            data = os.read(terminal, 4096)
        except OSError:  # Linux's end of a closed terminal
            data = b""
        if not data:
            break
        sys.stdout.buffer.write(data)
        sys.stdout.buffer.flush()
        waiting += data.decode("utf-8", "replace")
        # A question is a line still open, ending in ": " (read -p).
        if waiting.endswith(": "):
            for text, answer in answers:
                if text in waiting.rsplit("\n", 1)[-1]:
                    os.write(terminal, answer.encode() + b"\n")
                    waiting = ""
                    break
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])


if __name__ == "__main__":
    sys.exit(main())
