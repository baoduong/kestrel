import socket
import sys

with socket.socket(socket.AF_UNIX) as witness:
    witness.settimeout(10)
    witness.connect(sys.argv[1])
    # Repetition writes each byte, unlike reserving zero-filled virtual pages.
    resident = b'x' * (264 * 1024 * 1024)
    witness.sendall(b'R')
    witness.recv(1)
