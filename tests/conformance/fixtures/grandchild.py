import os
import signal
import socket
import sys

if os.fork() == 0:
    signal.alarm(12)  # Fail closed if the harness disappears.
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    with socket.socket(socket.AF_UNIX) as witness:
        witness.connect(sys.argv[1])
        witness.recv(1)
else:
    os.wait()
