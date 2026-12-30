"""Run a focused native check with no write access to a player's profile."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile

CORE = 'firn-afterglow'
WARM_LIMIT = 64
VERIFY = Path('/usr/local/bin/verify-required-volumes.py')
CARGO = Path.home() / '.cargo/bin/cargo'
DISK_DENIED = re.compile(
    r"Command '\['/usr/sbin/diskutil', 'info', '-plist', '[^']+'\]' returned non-zero exit status 1\."
    r"|\[Errno (?:1|13)\] (?:Operation not permitted|Permission denied): '/usr/sbin/diskutil'"
)


def digest(file: Path) -> str:
    result = hashlib.sha256()
    with file.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            result.update(chunk)
    return result.hexdigest()


def tests_passed(output: str, expected=None) -> bool:
    summary = re.search(r'^test result: ok\. ([1-9]\d*) passed; 0 failed; (\d+) ignored;', output, re.M)
    return (summary is not None and output.count('test result:') == 1
            and (expected is None or sum(map(int, summary.groups())) == expected))


def profile(state: Path, target: Path) -> dict:
    home = state / 'test-home'
    home.mkdir(exist_ok=True)
    return dict(os.environ, CARGO_HOME=str(Path.home() / '.cargo'),
                RUSTUP_HOME=str(Path.home() / '.rustup'), CARGO_TARGET_DIR=str(target),
                CARGO_NET_OFFLINE='true', FIRN_PRIVATE_LOOPBACK_SOAK='0',
                HOME=str(home), CFFIXED_USER_HOME=str(home),
                XDG_CONFIG_HOME=str(home), RUST_TEST_THREADS='3', CARGO_BUILD_JOBS='3')


def guard(target: Path, gib: int) -> list:
    return [str(VERIFY), '--volume', 'External', '--min-free-gib', '100',
            '--required-bytes', str(gib * 2**30), '--path', str(target)]


def preflight(target: Path, gib: int, *, focused=False) -> bool:
    """Only the read-only disk identity query can select the small-test fallback."""
    probe = sp.run(guard(target, gib), stdout=sp.PIPE, text=True)
    report = json.loads(probe.stdout)['volumes']
    if len(report) != 1 or report[0]['volume'] != 'External':
        raise ValueError('unexpected disk report')
    volume = report[0]
    free = volume['free_bytes']
    if free is not None and free < (100 + gib) * 2**30:
        raise ValueError('preflight failed: insufficient space for the write and reserve')
    if not probe.returncode and volume['healthy'] is True and free is not None:
        return True
    if (focused and probe.returncode == 75 and volume['healthy'] is False
            and free is None and DISK_DENIED.fullmatch(volume['reason'])):
        return False
    raise ValueError(f"preflight failed: {volume['reason']}")


def fingerprint(root: Path, package: str, *, dependencies=False) -> str:
    # Include untracked source, manifests and configuration in a dirty working slot.
    paths = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/config.toml',
             'crates/firn-afterglow/Cargo.toml', 'crates/firn-sim', 'packaging/macos/Info.plist',
             'data', 'assets']
    if not dependencies:
        paths.append('crates/' + CORE if package == CORE else 'crates')
    names = sp.check_output(['git', 'ls-files', '-z', '--cached', '--others',
                             '--exclude-standard', '--', *paths], cwd=root)
    digest = hashlib.sha256()
    for name in sorted(set(names.rstrip(b'\0').split(b'\0'))):
        file = root / os.fsdecode(name)
        digest.update(name + b'\0')
        if file.is_file():
            digest.update(hashlib.sha256(file.read_bytes()).digest())
        else:
            digest.update(b'missing')
    return digest.hexdigest()


def compile_tests(root: Path, target: Path, package: str, env: dict, out) -> dict:
    cmd = [*guard(target, 10), '--exec', str(CARGO)]
    if package == 'firn-app':
        for key, value in [('opt-level',0), ('debug',0), ('codegen-units',256)]:
            cmd += ['--config', f'profile.test.package.firn-app.{key}={value}']
    cmd += ['test', '--locked', '--offline', '--no-run', '--lib', '--timings',
            '--message-format=json', '-p', package]
    if package == 'firn-app':
        cmd += ['--features', 'rhythm']
    result = {"search": []}
    with sp.Popen(cmd, cwd=root, env=env, stdout=sp.PIPE, stderr=out, text=True) as job:
        for line in job.stdout:
            try:
                item = json.loads(line)
            except ValueError:
                out.write(line)
                continue
            if item.get('reason') == 'compiler-message':
                out.write(item['message']['rendered'])
            if item.get('reason') != 'compiler-artifact':
                continue
            name = item['target']['name']
            if name == package.replace('-', '_') and item['executable']:
                result['test'] = item['executable']
            for file in item['filenames']:
                if file.endswith(('.rlib', '.dylib')):
                    result['search'].append(str(Path(file).parent))
            if name in ('firn_sim', 'glam'):
                for file in item['filenames']:
                    if file.endswith('.rlib'):
                        result[name] = file
        if job.wait() or 'test' not in result:
            raise ValueError('could not build focused tests')
    return result


def build_digests(build: dict, target: Path, package: str) -> dict:
    # The small Afterglow build links these two previously built libraries.
    keys = ('test', 'firn_sim', 'glam') if package == CORE else ('test',)
    result = {}
    for key in keys:
        path = Path(build[key])
        if not (path.is_file() and path.resolve() == path and path.is_relative_to(target)):
            raise ValueError(f'unexpected focused output: {path}')
        result[key] = [str(path), digest(path)]
    return result


def small_test(root: Path, package: str, warm: dict, tmp: Path, env: dict, out) -> Path:
    """Never invoke Cargo, download tools or write to External on a skipped check."""
    if package != CORE:
        if warm.get('source') != fingerprint(root, package):
            raise ValueError('no matching warm test executable')
        return Path(warm['test'])
    if warm.get('dependencies') != fingerprint(root, CORE, dependencies=True):
        raise ValueError('ask the integration slot to refresh the simulation libraries')
    sim = Path(warm['firn_sim'])
    search = [f'-Ldependency={folder}' for folder in sorted(set(warm['search']))]
    test = tmp / 'afterglow'
    rustc = CARGO.with_name('rustc')
    sp.run([rustc, '--edition=2024', '--test', 'crates/firn-afterglow/src/lib.rs',
            '--crate-name', 'firn_afterglow', '-Copt-level=1', *search,
            '--extern', 'firn_sim=' + str(sim), '--extern', 'glam=' + warm['glam'],
            '-o', test], cwd=root, env=dict(env, TMPDIR=str(tmp)), check=True,
           stdout=out, stderr=sp.STDOUT)
    return test


def warm_selection(exe: Path, filters: list[str], root: Path, env: dict, out) -> list[str]:
    """Bound the actual test set before a denied disk query can trigger any tests."""
    listing = sp.run([exe, '--list', *filters], cwd=root, env=env, text=True,
                     stdout=sp.PIPE, stderr=sp.STDOUT)
    print(listing.stdout, file=out)
    rows = [line for line in listing.stdout.splitlines() if line]
    count = re.fullmatch(r'(\d+) tests?, 0 benchmarks?', rows[-1]) if rows else None
    names = [line.removesuffix(': test') for line in rows[:-1] if line.endswith(': test')]
    if (listing.returncode or not count or not 1 <= len(names) <= WARM_LIMIT
            or int(count[1]) != len(names) or len(set(names)) != len(rows) - 1
            or any(not name or name.startswith('-') for name in names)
            or any(not any(f in name for name in names) for f in filters)):
        raise ValueError(f'skipped preflight needs 1–{WARM_LIMIT} matching tests')
    return names


def focus(root: Path, state: Path, package: str, filters: list[str]) -> None:
    if package not in (CORE, 'firn-app', 'firn-sim', 'firn-world'):
        raise ValueError('choose a Firn library')
    if any(s.startswith('-') for s in filters):
        raise ValueError('supply test name filters only')
    target = (root / 'target').resolve(strict=True)
    env = profile(state, target)
    if package == 'firn-app':
        # Unoptimized loopback tests keep two games on the same thread stack.
        env.setdefault('RUST_MIN_STACK', str(16 * 1024**2))
    cache = state / (package + '.json')
    log = state / (package + '.log')
    with log.open('w+') as out, tempfile.TemporaryDirectory(dir=state) as tmp:
        ok = preflight(target, 10, focused=True)
        print('preflight: verified' if ok else 'preflight: skipped (sandbox)', file=out, flush=True)
        if not ok and ((not filters and package != CORE) or any(not f.strip() for f in filters)):
            raise ValueError('supply a nonempty test name filter after skipped preflight')
        expected = None
        source = fingerprint(root, package)
        if ok:
            build = compile_tests(root, target, package, env, out)
            build.update(package=package, source=source,
                         dependencies=fingerprint(root, package, dependencies=True),
                         digests=build_digests(build, target, package))
            exe = Path(build['test'])
        else:
            print('preflight: skipped (sandbox)')
            build = json.loads(cache.read_text())
            if (build.get('package') != package
                    or build.get('digests') != build_digests(build, target, package)):
                raise ValueError('no matching warm build, refresh after preflight')
            exe = small_test(root, package, build, Path(tmp), env, out)
            names = warm_selection(exe, filters, root, env, out)
            expected = len(names)
            filters = ['--exact', *names]
        if source != fingerprint(root, package):
            raise ValueError('source changed while compiling')
        out.seek(0)
        if ok and 'preflight: skipped' in out.read():
            raise ValueError('build skipped preflight')
        out.seek(0, os.SEEK_END)
        # A typo in a test filter must not turn zero tests into a green result.
        run = sp.run([exe, *filters], cwd=root, env=env, text=True,
                     stdout=sp.PIPE, stderr=sp.STDOUT)
        print(run.stdout, file=out)
        if (run.returncode or not tests_passed(run.stdout, expected)
                or 'preflight: skipped' in run.stdout):
            raise ValueError(f'focused check failed, see {log}')
        if (source != fingerprint(root, package)
                or build['digests'] != build_digests(build, target, package)):
            raise ValueError('source or executable changed during focused check')
        if ok:
            cache.write_text(json.dumps(build))
        print(run.stdout.strip().splitlines()[-1])
        print(log)
