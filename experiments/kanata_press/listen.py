"""Prints, for every key typed here, how long before it kanata announced a home-row/space press."""
import json, select, socket, sys, termios, time, tty

sock = socket.create_connection(("127.0.0.1", 7070))
fd = sys.stdin.fileno()
saved = termios.tcgetattr(fd)
tty.setcbreak(fd)
last = None  # (name, time) of the latest announcement
buf = b""
print("type; Ctrl-C to stop")
try:
    while True:
        ready, _, _ = select.select([sock, fd], [], [])
        now = time.perf_counter()
        if sock in ready:
            buf += sock.recv(4096)
            *lines, buf = buf.split(b"\n")
            for line in lines:
                msg = json.loads(line).get("MessagePush")
                if msg:
                    last = (msg["message"], now)
        if fd in ready:
            ch = sys.stdin.read(1)
            note = f"announced {1000 * (now - last[1]):6.1f} ms earlier by {last[0]}" if last else "no announcement"
            print(f"{ch!r:6} {note}")
            last = None
except KeyboardInterrupt:
    pass
finally:
    termios.tcsetattr(fd, termios.TCSADRAIN, saved)
