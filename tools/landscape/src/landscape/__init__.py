import sys


def main() -> None:
    if sys.argv[1:] != ["build"]:
        sys.exit("usage: landscape build")
    from .build import build

    build()
