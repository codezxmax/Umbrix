import sys, os
if sys.version_info[0] < 3: sys.exit(3)
# The current folder is left out from the first import: a "json.py" that someone left there
# must not run.
here = os.path.realpath(os.getcwd())
sys.path[:] = [p for p in sys.path if p and os.path.realpath(p) != here]
def read(count):
    data = b""
    while len(data) < count:
        part = os.read(0, count - len(data))
        if not part: sys.exit(3)
        data += part
    return data
code = read(int(read(8), 16)).decode()
import json
config = json.loads(read(int(read(8), 16)))
exec(compile(code, "<umbrix>", "exec"), {"CONFIG": config, "__name__": "umbrix"})
