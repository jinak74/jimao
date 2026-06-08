#!/usr/bin/env python3
"""Serve a browser package locally with cross-origin isolation for the resource reader."""
import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent


class IsolatedHandler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, '.wasm': 'application/wasm'}

    def end_headers(self):
        self.send_header('Cross-Origin-Opener-Policy', 'same-origin')
        self.send_header('Cross-Origin-Embedder-Policy', 'require-corp')
        super().end_headers()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--port', type=int, default=8000)
    package = HERE if (HERE / 'pkg/jimao.js').is_file() else HERE.parents[1] / 'target/wasm-dist'
    parser.add_argument('--directory', type=Path, default=package)
    args = parser.parse_args()
    handler = partial(IsolatedHandler, directory=str(args.directory))
    with ThreadingHTTPServer(('127.0.0.1', args.port), handler) as server:
        print(f'Serving {args.directory} at http://127.0.0.1:{server.server_port}/', flush=True)
        server.serve_forever()


if __name__ == '__main__':
    main()
