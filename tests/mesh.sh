#!/usr/bin/env bash
# Run as an ordinary user. Network and device changes stay inside fresh namespaces.
set -euo pipefail
bin="$(realpath "${1:?pass the Linux litelink executable}")"
if [[ "${2:-}" != isolated ]]; then
  exec unshare -Urn -- bash "$0" "$bin" isolated
fi
tmp=$(mktemp -d)
children=()
cleanup(){
  for pid in "${children[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait || true
  for log in "$tmp"/*.log; do
    [[ -f "$log" ]] && grep -E 'EasyTier|^虚拟地址|^Error:' "$log" || true
  done
  rm -f "$tmp"/{a,b}.log "$tmp"/{a,b}/network.json
  rmdir "$tmp"/{a,b} "$tmp" 2>/dev/null || true
}
trap cleanup EXIT
ip link set lo up
unshare -n sleep 150 &
child=$!
children+=("$child")
sleep .2
other=(nsenter -t "$child" -n)
ip link add uplink0 type veth peer name uplink1
ip link set uplink1 netns "$child"
ip addr add 192.0.2.1/24 dev uplink0
ip link set uplink0 up
"${other[@]}" ip link set lo up
"${other[@]}" ip addr add 192.0.2.2/24 dev uplink1
"${other[@]}" ip link set uplink1 up
python3 "$(dirname "$0")/network.py" "$bin" "$child"
token=$("$bin" --dir "$tmp/a" --ip 10.83.0.1 --seed udp://192.0.2.1:11010 create | grep '^litelink1\.')
# Enter the token at a local pseudo-terminal as the interactive CLI expects.
printf '%s\n' "$token" | python3 -c '
import os,pty,sys,select,time
token=sys.stdin.buffer.readline()
pid,fd=pty.fork()
if not pid:os.execl(sys.argv[1],"litelink","--dir",sys.argv[2],"--ip","10.83.0.2","join")
assert select.select([fd],[],[],8)[0]
os.read(fd,1024)
time.sleep(.1)
os.write(fd,token)
assert os.waitpid(pid,0)[1]==0
' "$bin" "$tmp/b"
unset token
"$bin" --dir "$tmp/a" mesh >"$tmp/a.log" 2>&1 &
children+=("$!")
"${other[@]}" "$bin" --dir "$tmp/b" mesh >"$tmp/b.log" 2>&1 &
children+=("$!")
for i in {1..35}; do
  if ping -q -W 1 -c 1 10.83.0.2 >/dev/null 2>&1; then break; fi
  sleep .4
done
ip -br addr
"${other[@]}" ip -br addr
ping -q -W 2 -c 2 10.83.0.2
"${other[@]}" ping -q -W 2 -c 2 10.83.0.1
"${other[@]}" python3 -c 'import socket
with socket.socket() as s:
 s.settimeout(10); s.bind(("10.83.0.2",32871)); s.listen()
 c,_=s.accept(); c.sendall(c.recv(10)); c.close()' &
echo_pid=$!
sleep .4
python3 -c 'import socket
with socket.create_connection(("10.83.0.2",32871),timeout=5) as s:
 s.sendall(b"test"); assert s.recv(10)==b"test"; print("TCP echo verified")'
wait "$echo_pid"

python3 "$(dirname "$0")/linux_web.py" "$bin" "$child"
