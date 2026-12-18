"""Check the resolved production graph, including the parent of every JS edge."""
import subprocess


def validate(lines):
    stack = []
    for line in lines:
        fields = line.split()
        depth = int(fields[0])
        name = fields[1]
        del stack[depth:]
        if depth != len(stack):
            raise ValueError("Malformed Cargo tree")
        path = stack + [name]
        if name in {"eframe", "egui", "quick-js", "opus-decoder"}:
            raise ValueError("Unexpected production dependency " + " -> ".join(path))
        if name in {"rquickjs", "rquickjs-core", "rquickjs-sys", "libquickjs-sys", "boa_engine", "v8", "deno_core"}:
            raise ValueError("Unexpected JS consumer " + " -> ".join(path))
        stack.append(name)
    if not stack:
        raise ValueError("No production dependencies")


if __name__ == "__main__":
    tree = subprocess.check_output([
        "cargo", "tree", "--locked", "--manifest-path", "prototypes/studio-slint/Cargo.toml",
        "--features", "live,catalog", "--edges", "normal", "--prefix", "depth",
        "--format", " {p}",
    ], encoding="utf8")
    validate(tree.splitlines())
