"""Run the independent P2P suites on a disposable, explicitly configured Rust server."""
from run_reference_p2p import main

if __name__ == "__main__":
    raise SystemExit(main(default_server="rust"))
