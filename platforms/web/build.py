#!/usr/bin/env python3
"""Build the opt-in browser client and package its host page and game resources."""
import argparse
import html
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

HOST = Path(__file__).resolve().parent
ROOT = HOST.parents[1]


THREADS_TOOLCHAIN = 'nightly-2026-10-15'


THREADS_RUSTFLAGS = ' '.join((
    '-C target-feature=+atomics,+bulk-memory',
    *(f'-C link-arg={arg}' for arg in (
        '--shared-memory', '--import-memory', '--max-memory=4294967296',
        '--export=__wasm_init_tls', '--export=__tls_size', '--export=__tls_align', '--export=__tls_base',
    )),
))


def build_label(profile, network, threads=False):
    """Name this package in the page footer and diagnostics: source revision, profile and mode."""
    try:
        revision = subprocess.check_output(['git', 'describe', '--tags', '--always', '--dirty'],
                                           cwd=ROOT, text=True, stderr=subprocess.DEVNULL).strip()
    except (OSError, subprocess.CalledProcessError):
        revision = 'unknown revision'
    mode = 'JOL' if network else 'single player'
    return f'Build {revision} · {profile} · {mode}' + (' · threads' if threads else '')


def package_host(stage, destination, network, label=None):
    """Publish only this mode's host files, retiring known network-only outputs."""
    host = (HOST / 'host.js').read_text(encoding='utf-8')
    page = (HOST / 'index.html').read_text(encoding='utf-8')
    if label:
        page = page.replace('<span id="build">Unpackaged page</span>', f'<span id="build">{html.escape(label)}</span>')
    optional_files = ('network.js', 'lobby.js', 'lan_rtc.js', 'jol-quic.js')
    if network:
        host = (
            "import { connectJol, jolLaunchOptions } from './jol-quic.js';\n"
            "globalThis.jimaoJolConnect = connectJol;\n"
            "globalThis.jimaoJolLaunchOptions = () => jolLaunchOptions(location.search);\n"
        ) + host
        page = page.replace(
            'Single player. Select your extracted Yuri’s Revenge game folder. Files stay on this computer.',
            'Local game files stay on this computer. Use a JOL room invitation to play online.',
        )
        shutil.copyfile(HOST / 'jol-quic.js', stage / 'jol-quic.js')
    (stage / 'host.js').write_text(host, encoding='utf-8')
    (stage / 'index.html').write_text(page, encoding='utf-8')
    for name in ('retail-store.js', 'serve.py', 'jimao-icon.png'):
        shutil.copyfile(HOST / name, stage / name)
    destination.mkdir(exist_ok=True)
    maps = destination / 'Maps'
    maps.mkdir(exist_ok=True)
    shutil.copy(ROOT / 'data' / 'maps' / 'Sableline_Relay_16.map', maps)
    (maps / 'Arctic_Circle_16_Ice_Passages.map').unlink(missing_ok=True)
    terrain = destination / 'pkg/Terrain'
    terrain.mkdir(parents=True, exist_ok=True)
    for name in ('jim_ice.mix', 'jim_ice_tiles.ini'):
        shutil.copyfile(ROOT / 'data' / 'terrain' / name, terrain / name)
    for name in ('index.html', 'host.js', 'retail-store.js', 'serve.py', 'jimao-icon.png', *optional_files):
        if (stage / name).exists():
            shutil.copyfile(stage / name, destination / name)
        elif name in optional_files:
            (destination / name).unlink(missing_ok=True)


def snapshot_layout(target):
    """The saved-game layout id the browser build compiles in instead of tracing the saved types
    at run time (src/sim/snapshot.rs), from this source built for the host."""
    return subprocess.check_output([
        'cargo', 'run', '-p', 'jimao-core', '--bin', 'snapshot-layout',
        '--profile', 'fast', '--locked', '--target-dir', str(target),
    ], cwd=ROOT, text=True).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)

    parser.add_argument('--profile', choices=['wasm', 'fast', 'release'], default='wasm')
    parser.add_argument('--network', action='store_true', help='Enable JOL invitations over WebTransport')
    parser.add_argument('--threads', action='store_true', help=f'Run simulation work on a Web Worker pool (builds with {THREADS_TOOLCHAIN})')
    args = parser.parse_args()
    lock = tomllib.loads((ROOT / 'Cargo.lock').read_text(encoding='utf-8'))
    version, = {p['version'] for p in lock['package'] if p['name'] == 'wasm-bindgen'}
    cli = shutil.which('wasm-bindgen')
    if not cli or subprocess.check_output([cli, '--version'], text=True).strip() != f'wasm-bindgen {version}':
        parser.error(f'Install the matching binding CLI: cargo install wasm-bindgen-cli --version {version} --locked')
    features = 'wasm-net' if args.network else 'wasm'
    threads = ['-Z', 'build-std=std,panic_abort'] if args.threads else []
    target = (ROOT / (os.environ.get('CARGO_TARGET_DIR') or 'target')).resolve()
    env = {**os.environ, 'JIMAO_SNAPSHOT_LAYOUT': snapshot_layout(target)}
    if args.threads:
        env |= {'RUSTUP_TOOLCHAIN': THREADS_TOOLCHAIN, 'RUSTFLAGS': THREADS_RUSTFLAGS}
    subprocess.run([
        'cargo', 'rustc', '-p', 'jimao', '--lib', *threads,
        '--target-dir', str(target),
        '--target', 'wasm32-unknown-unknown', '--no-default-features', '--features', f'{features},wasm-threads' if args.threads else features,
        '--profile', args.profile, '--locked', '--crate-type', 'cdylib',
        '--', '-C', 'link-arg=-zstack-size=8388608',
    ], cwd=ROOT, env=env, check=True)
    binary = target / 'wasm32-unknown-unknown' / args.profile / 'jimao.wasm'
    (ROOT / 'target').mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='wasm-package-', dir=ROOT / 'target') as temporary:
        stage = Path(temporary)
        subprocess.run([cli, '--target', 'web', '--out-dir', str(stage / 'pkg'), str(binary)], check=True)
        destination = ROOT / 'target/wasm-dist'

        package_host(stage, destination, args.network, build_label(args.profile, args.network, args.threads))
        shutil.copytree(stage / 'pkg', destination / 'pkg', dirs_exist_ok=True)
        legacy_fonts = destination / 'pkg' / 'fonts'
        if legacy_fonts.is_dir():
            shutil.rmtree(legacy_fonts)
    serve = 'python3 target/wasm-dist/serve.py'
    print(f'Browser build: {destination}\nServe with: {serve}')


if __name__ == '__main__':
    main()
