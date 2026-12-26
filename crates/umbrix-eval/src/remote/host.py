# The Python side of `usar python "..."`: imports libraries and works on their objects for
# an Umbrix program. See mod.rs for the conversation.
import asyncio, base64, datetime, enum, importlib, importlib.util, inspect, io, json, math
import linecache, os, re, signal, sys, threading, traceback, types, weakref

MARK, FOLDERS, BASE = CONFIG["mark"].encode(), CONFIG["folders"], CONFIG["base"]
HOST = "<umbrix>"
MAX_DEPTH = 100
MAX_ITEMS = 50_000_000
INT_MIN, INT_MAX = -(2 ** 63), 2 ** 63 - 1
PLAIN = {int, float, str, bool, type(None)}

# The program talks through copies of the standard streams that nobody else knows, so what
# a library prints or reads by itself never mixes with the messages.
channel_in, channel_out = os.dup(0), os.dup(1)
if os.name == "nt":
    import msvcrt
    msvcrt.setmode(channel_in, os.O_BINARY)
    msvcrt.setmode(channel_out, os.O_BINARY)
nothing = os.open(os.devnull, os.O_RDONLY)
os.dup2(nothing, 0)
os.close(nothing)
os.dup2(2, 1)
# Ctrl+C ends everything at once instead of showing where Python was.
try:
    signal.signal(signal.SIGINT, signal.SIG_DFL)
except ValueError:
    pass

writing = threading.Lock()
# Whoever talks with the program: the threads of a library take turns.
talking = threading.Condition()
running = 0
ending = False


def send(message):
    data = json.dumps(message, ensure_ascii=True, separators=(",", ":")).encode()
    with writing:
        view = memoryview(MARK + b".%08x" % len(data) + data)
        while view:
            view = view[os.write(channel_out, view):]


def read_exactly(count):
    parts = []
    while count:
        part = os.read(channel_in, min(count, 1 << 20))
        if not part:
            raise EOFError
        parts.append(part)
        count -= len(part)
    return b"".join(parts)


def receive():
    return json.loads(read_exactly(int(read_exactly(8), 16)))


class Output(io.TextIOBase):
    """What a library shows with print(): it goes to the program, which shows it in order."""

    encoding = "utf-8"
    errors = "replace"

    def __init__(self):
        self.pending = []

    def writable(self):
        return True

    def fileno(self):
        return 1

    def write(self, text):
        if not isinstance(text, str):
            raise TypeError("write() argument must be str, not " + type(text).__name__)
        self.pending.append(text)
        if "\n" in text:
            self.flush()
        return len(text)

    def flush(self):
        if self.pending:
            text, self.pending = "".join(self.pending), []
            try:
                send(["out", text.encode("utf-8", "replace").decode()])
            except OSError:
                pass

    @property
    def buffer(self):
        return OutputBytes(self)


class OutputBytes(io.RawIOBase):
    def __init__(self, text):
        self.text = text

    def writable(self):
        return True

    def write(self, data):
        self.text.write(bytes(data).decode("utf-8", "replace"))
        return len(data)

    def flush(self):
        self.text.flush()


sys.stdout = sys.__stdout__ = Output()


def after_fork():
    # A copy of this process must not take part in the conversation.
    os.close(channel_in)
    os.close(channel_out)
    sys.stdout = sys.stderr


if hasattr(os, "register_at_fork"):
    os.register_at_fork(after_in_child=after_fork)


class ErrorDeUmbrix(Exception):
    """An action of the program failed while a library was calling it."""


class Unfit(Exception):
    """A value that Umbrix cannot hold as it is."""


# Objects that the program refers to: number -> [object, times it was handed over].
objects = {}
numbers = {}
last_number = 0


def refer(x):
    global last_number
    number = numbers.get(id(x))
    if number is None:
        last_number += 1
        number = numbers[id(x)] = last_number
        objects[number] = [x, 0]
    objects[number][1] += 1
    return {"o": [number, type(x).__name__]}


def release(released):
    for number in released:
        entry = objects.get(number)
        if entry:
            entry[1] -= 1
            if not entry[1]:
                del objects[number], numbers[id(entry[0])]


class Action:
    """An action of the program that a library can call."""

    def __init__(self, number):
        self.number = number

    def __call__(self, *args, **kwargs):
        return call_program(self.number, args, kwargs)

    def __repr__(self):
        return "<accion de Umbrix>"

    def __del__(self):
        forgotten.append(self.number)


actions = {}
forgotten = []


def call_program(number, args, kwargs):
    with talking:
        # A thread of its own waits until the program asks for something else.
        while not running:
            if ending:
                raise ErrorDeUmbrix("el programa ya terminó")
            talking.wait()
        sys.stdout.flush()
        send(["call", number, [encode(a) for a in args], {k: encode(v) for k, v in kwargs.items()}])
        while True:
            message = receive()
            if message[1] == "ret":
                release(message[0])
                return decode(message[2])
            if message[1] == "raise":
                release(message[0])
                error = ErrorDeUmbrix(message[2])
                error.number = message[3]
                raise error
            # The action used Python too.
            answer(message)


def encode(x):
    try:
        return convert(x, set(), [0], False)
    except RecursionError:
        return refer(x)


def keep(x):
    """Like encode, for the middle of `a.b().c`: only what has no attributes is converted."""
    return None if x is None else refer(x)


def text(x):
    try:
        x.encode()
    except UnicodeEncodeError:
        raise Unfit("El texto de Python tiene letras que no son Unicode válido: " + ascii(x[:40]))
    return x


def integer(x):
    if not INT_MIN <= x <= INT_MAX:
        shown = str(x) if x.bit_length() < 400 else "de %d bits" % x.bit_length()
        raise Unfit("El entero " + shown + " no cabe en un 'int' de Umbrix")
    return x


def convert(x, path, count, whole):
    """The form in which a value travels. `whole` asks for a copy also of what is not plain
    data, like an array or a set."""
    kind = type(x)
    if x is None or kind is bool:
        return x
    if kind is int:
        return integer(x)
    if kind is float:
        return x if math.isfinite(x) else {"f": "nan" if x != x else "inf" if x > 0 else "-inf"}
    if kind is str:
        return text(x)
    if kind is list or kind is tuple:
        return convert_items(x, x, path, count, whole)
    if kind is dict:
        if all(type(k) is str for k in x):
            return convert_entries(x, x, path, count, whole)
        if whole:
            if all(isinstance(k, (str, int)) and not isinstance(k, bool) for k in x):
                return convert_entries(x, {str(k): v for k, v in x.items()}, path, count, whole)
            raise Unfit("Las claves de un mapa de Umbrix son textos, y este dict tiene otras")
        return refer(x)
    if kind in (bytes, bytearray):
        return {"b": base64.b64encode(x).decode()}
    if isinstance(x, enum.Enum):
        return convert(x.value, path, count, whole) if whole else refer(x)
    if isinstance(x, (datetime.date, datetime.time)):
        return refer(x) if x != x else text(x.isoformat())
    # The numbers and texts of numpy, and types that extend the usual ones.
    if kind.__module__ == "numpy" and hasattr(x, "item") and getattr(x, "shape", None) == ():
        inner = x.item()
        return refer(x) if type(inner) is kind else convert(inner, path, count, whole)
    if isinstance(x, bool):
        return bool(x)
    if isinstance(x, int):
        return integer(int(x))
    if isinstance(x, float):
        return convert(float(x), path, count, whole)
    if isinstance(x, str):
        return text(str.__str__(x))
    return convert_whole(x, path, count) if whole else refer(x)


def convert_items(x, items, path, count, whole):
    kinds = set(map(type, items))
    count[0] += len(items) + 1
    if count[0] > MAX_ITEMS:
        raise Unfit("El valor de Python es demasiado grande para copiarlo a Umbrix")
    # Long lists of numbers or texts travel without looking at each one here.
    if kinds == {int} and INT_MIN <= min(items) and max(items) <= INT_MAX:
        return list(items)
    if kinds <= {bool, type(None)} or kinds == {float} and math.isfinite(sum(items)):
        return list(items)
    if id(x) in path or len(path) >= MAX_DEPTH:
        raise RecursionError
    path.add(id(x))
    out = [convert(i, path, count, whole) for i in items]
    path.discard(id(x))
    return out


def convert_entries(x, entries, path, count, whole):
    if id(x) in path or len(path) >= MAX_DEPTH:
        raise RecursionError
    path.add(id(x))
    count[0] += len(entries) + 1
    if count[0] > MAX_ITEMS:
        raise Unfit("El valor de Python es demasiado grande para copiarlo a Umbrix")
    out = {text(k): convert(v, path, count, whole) for k, v in entries.items()}
    path.discard(id(x))
    return {"d": out}


def convert_whole(x, path, count):
    kind = type(x)
    if isinstance(x, tuple) and hasattr(x, "_asdict"):
        return convert_entries(x, x._asdict(), path, count, True)
    if hasattr(x, "tolist") and callable(x.tolist):
        return convert(x.tolist(), path, count, True)
    if hasattr(x, "to_dicts"):
        return convert(x.to_dicts(), path, count, True)
    # A pandas table: one map for each row.
    if kind.__module__.startswith("pandas") and hasattr(x, "to_dict") and hasattr(x, "columns"):
        return convert(x.to_dict("records"), path, count, True)
    if hasattr(x, "keys") and hasattr(x, "__getitem__"):
        return convert(dict(x), path, count, True)
    if hasattr(x, "__dataclass_fields__"):
        fields = {name: getattr(x, name) for name in x.__dataclass_fields__}
        return convert_entries(x, fields, path, count, True)
    if hasattr(x, "__iter__"):
        items = []
        for item in x:
            items.append(item)
            if len(items) > MAX_ITEMS:
                raise Unfit("El valor de Python es demasiado grande para copiarlo a Umbrix")
        return convert_items(x, items, path, count, True)
    raise Unfit(
        "Un objeto '" + kind.__name__ + "' de Python no tiene un equivalente en Umbrix; usa sus campos y acciones"
    )


def decode(x):
    kind = type(x)
    if kind is list:
        kinds = set(map(type, x))
        return x if kinds <= PLAIN else [decode(i) for i in x]
    if kind is not dict:
        return x
    # Always one entry that says what it is, so data can never pass for something else.
    ((tag, v),) = x.items()
    if tag == "d":
        return {k: decode(i) for k, i in v.items()}
    if tag == "o":
        return objects[v][0]
    if tag == "f":
        return float(v)
    if tag == "a":
        found = actions.get(v)
        action = found() if found else None
        if action is None:
            action = Action(v)
            actions[v] = weakref.ref(action)
        else:
            # The program counts each time it hands over an action.
            forgotten.append(v)
        return action
    if tag == "tupla":
        return tuple(decode(v))
    if tag == "conjunto":
        return set(decode(v))
    if tag == "bytes":
        return base64.b64decode(v)
    if tag == "corte":
        return slice(*decode(v))
    if tag == "fecha":
        return moment(v)
    raise ValueError("mensaje desconocido: " + tag)


def moment(v):
    if isinstance(v, int):
        epoch = datetime.datetime(1970, 1, 1, tzinfo=datetime.timezone.utc)
        return epoch + datetime.timedelta(milliseconds=v)
    if len(v) == 10:
        return datetime.date.fromisoformat(v)
    # Before Python 3.11 the final Z is not understood.
    return datetime.datetime.fromisoformat(v[:-1] + "+00:00" if v.endswith("Z") else v)


def finish(x):
    """The result of a call, waiting for it if it is asynchronous."""
    if inspect.iscoroutine(x):
        return event_loop().run_until_complete(x)
    return x


loop = None


def event_loop():
    global loop
    if loop is None:
        loop = asyncio.new_event_loop()
        asyncio.set_event_loop(loop)
    return loop


def import_module(name):
    if name.startswith(("./", "../")):
        path = os.path.normpath(os.path.join(BASE, name))
        short = os.path.splitext(os.path.basename(path))[0]
        if not os.path.isfile(path):
            raise Unfit("No existe el archivo de Python '" + path + "'")
        known = sys.modules.get("umbrix_local." + path)
        if known:
            return known
        folder = os.path.dirname(path)
        # At the end: a file called like a module of Python must not take its place.
        if folder not in sys.path:
            sys.path.append(folder)
        spec = importlib.util.spec_from_file_location(short, path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["umbrix_local." + path] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            del sys.modules["umbrix_local." + path]
            raise
        return module
    return importlib.import_module(name)


pieces = 0


def run_code(code):
    global pieces
    pieces += 1
    name = "<codigo %d>" % pieces if pieces > 1 else "<codigo>"
    module = types.ModuleType("codigo")
    # Kept so that errors can show their lines.
    linecache.cache[name] = (len(code), None, code.splitlines(True), name)
    exec(compile(code, name, "exec"), module.__dict__)
    return module


def pairs(x):
    if hasattr(x, "items") and callable(x.items):
        return iter(x.items())
    return enumerate(x)


OPERATIONS = {
    "+": lambda a, b: a + b,
    "-": lambda a, b: a - b,
    "*": lambda a, b: a * b,
    "/": lambda a, b: a / b,
    "%": lambda a, b: a % b,
    "==": lambda a, b: a == b,
    "!=": lambda a, b: a != b,
    "<": lambda a, b: a < b,
    "<=": lambda a, b: a <= b,
    ">": lambda a, b: a > b,
    ">=": lambda a, b: a >= b,
}


def perform(op, args):
    """What a message asks for, and how its result travels."""
    if op == "get":
        target, name, optional, kept = args
        target = decode(target)
        found = getattr(target, name, None) if optional else getattr(target, name)
        return (keep if kept else encode)(found)
    if op == "call":
        target, name, values, named, kept = args
        target = decode(target)
        if name is not None:
            target = getattr(target, name)
        result = finish(target(*[decode(v) for v in values], **{k: decode(v) for k, v in named.items()}))
        return (keep if kept else encode)(result)
    if op == "index":
        return (keep if args[2] else encode)(decode(args[0])[decode(args[1])])
    if op == "import":
        return refer(import_module(args[0]))
    if op == "set":
        return setattr(decode(args[0]), args[1], decode(args[2]))
    if op == "put":
        decode(args[0])[decode(args[1])] = decode(args[2])
        return None
    if op == "op":
        return encode(OPERATIONS[args[0]](decode(args[1]), decode(args[2])))
    if op == "neg":
        return encode(-decode(args[0]))
    if op == "text":
        return str(decode(args[0])).encode("utf-8", "replace").decode()
    if op == "len":
        return len(decode(args[0]))
    if op == "in":
        return bool(decode(args[1]) in decode(args[0]))
    if op == "int":
        return integer(int(decode(args[0])))
    if op == "float":
        return encode(float(decode(args[0])))
    if op == "iter":
        return refer(iter(decode(args[0])))
    if op == "pairs":
        return refer(pairs(decode(args[0])))
    if op == "copy":
        try:
            return convert(decode(args[0]), set(), [0], True)
        except RecursionError:
            raise Unfit("El valor de Python se contiene a sí mismo, o está demasiado anidado")
    if op == "code":
        return refer(run_code(args[0]))
    raise ValueError("orden desconocida: " + op)


def place_of(error):
    if isinstance(error, SyntaxError) and error.filename:
        return error.filename, error.lineno
    frames = traceback.extract_tb(error.__traceback__)
    own = [f for f in frames if f.filename != HOST and not f.filename.startswith("<frozen")]
    return (own[-1].filename, own[-1].lineno) if own else (None, None)


def explain(error):
    """An error as the program receives it: text, file, line, number of the error of the
    program that caused it, and library that is missing."""
    if isinstance(error, Unfit):
        return ["err", str(error), None, None, 0, None, True]
    file, line = place_of(error)
    number = getattr(error, "number", 0)
    if isinstance(error, SyntaxError):
        said = error.msg
    else:
        try:
            said = str(error)
        except Exception:
            said = ""
    # A KeyError only says the key, between quotes.
    message = type(error).__name__ + (": " + said if said else "")
    missing = error.name if isinstance(error, ModuleNotFoundError) else None
    message = message.encode("utf-8", "replace").decode()
    return ["err", message, file, line, number, missing, False]


def answer(message):
    """Attends a message. Returns false when the program ends."""
    global running, ending
    released, op, *args = message
    release(released)
    with talking:
        if op == "end":
            ending = True
        else:
            running += 1
        talking.notify_all()
    if op == "end":
        return False
    try:
        if op == "next":
            try:
                reply = ["ok", encode(next(decode(args[0])))]
            except StopIteration:
                reply = ["end"]
        else:
            reply = ["ok", perform(op, args)]
        # Now, so that a failure is part of this answer.
        reply = [reply]
    except BaseException as error:
        reply = [explain(error)]
        error.__traceback__ = None
    with talking:
        running -= 1
        sys.stdout.flush()
        if forgotten:
            count = len(forgotten)
            send(["free", forgotten[:count]])
            del forgotten[:count]
        send(reply[0])
    return True


def say_goodbye():
    try:
        sys.stdout.flush()
        send(["bye"])
    except (OSError, NameError):
        pass


# What the project installed goes before the rest, but never before Python itself.
at = next((i for i, p in enumerate(sys.path) if re.search("(site|dist)-packages", p)), len(sys.path))
sys.path[at:at] = FOLDERS
sys.argv = [""]

import atexit

# The first to be registered is the last to run.
atexit.register(say_goodbye)
send(["ready", "%d.%d.%d" % sys.version_info[:3], sys.executable])
try:
    while answer(receive()):
        pass
except (EOFError, OSError):
    # The program ended without saying it.
    os._exit(0)
