"""Manual, local private builds. The public release and Git refs are outside this tool."""
from __future__ import annotations

import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess as sp
import sys
import tempfile
import time

import check

SLOTS = ('main', 'client', 'terrain', 'checks', 'package')
WORK = SLOTS[1:4]
# Jobs sharing a parent can run concurrently. Every output belongs to one commit.
STEPS = {
    'suite': (),
    'cross': (),
    'review': (),
    'mac': (),
    'windows': (),
    'mac-local': ('mac',),
    'mac-remote': ('mac',),
    'win-tests': ('cross',),
    'win-remote': ('windows',),
}
GREEN = tuple(STEPS)
STEPS.update({'pack-mac': GREEN, 'pack-win': GREEN, 'sign': ('pack-mac', 'pack-win')})
ADAPTERS = set(STEPS) - {'suite'}
PRODUCERS = {'mac', 'windows', 'cross', 'pack-mac', 'pack-win', 'sign'}


def require(ok, why):
    if not ok:
        raise ValueError(why)


def git(tree: Path, *args: str) -> str:
    return sp.check_output(['git', '-C', tree, *args], text=True).strip()


def clean(tree: Path) -> str:
    require(not git(tree, 'status', '--porcelain'), f'uncommitted changes at {tree}')
    return git(tree, 'rev-parse', 'HEAD')


def store(file: Path, data):
    with tempfile.NamedTemporaryFile('w', dir=file.parent, delete=False) as tmp:
        json.dump(data, tmp, indent=2)
        tmp.write('\n')
    os.replace(tmp.name, file)


def read(file: Path):
    return json.loads(file.read_text())


@contextlib.contextmanager
def lock(file: Path):
    with file.open('a') as handle:
        fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


def layout(common: Path, trees: list[str]):
    require(len(trees) == len(SLOTS), 'supply the five working directories in slot order')
    result = {}
    for slot, raw in zip(SLOTS, trees):
        tree = Path(raw).resolve(strict=True)
        require(Path(git(tree, 'rev-parse', '--show-toplevel')) == tree, 'use worktree roots')
        require(Path(git(tree, 'rev-parse', '--path-format=absolute', '--git-common-dir')) == common,
                'all worktrees must share this repository')
        require((tree / '.git').is_file(), 'the primary checkout cannot be a slot')
        target = (tree / 'target').resolve(strict=True)
        require(target.is_dir() and not target.is_relative_to(tree), 'prepare a separate target')
        result[slot] = [str(tree), str(target)]
    require(len({row[1] for row in result.values()}) == len(SLOTS), 'shared Cargo target')
    return result


def slot(root: Path, key: str):
    require(key in SLOTS, f'unknown slot {key}')
    directory, cache = read(root / 'slots.json')[key]
    tree, target = Path(directory), Path(cache)
    require(target.is_dir() and (tree / 'target').resolve(strict=True) == target,
            f'wrong target in {key}')
    return tree, target


def open_work(root: Path, key: str, branch: str):
    require(key in WORK, 'choose client, terrain or checks')
    require(branch.startswith('work/') and not branch.endswith('/'), 'use a work/ branch')
    tree, _ = slot(root, key)
    with lock(root / 'work.lock'), lock(root / (key + '.lock')):
        jobs = root / 'pending.json'
        queue = read(jobs) if jobs.exists() else {}
        require(len(queue) < len(WORK), 'one batch waiting, integrate it before starting more work')
        require(key not in queue and branch not in queue.values(), 'slot or branch is already in use')
        clean(tree)
        git(tree, 'check-ref-format', '--branch', branch)
        base = clean(slot(root, 'main')[0])
        git(tree, 'switch', '-c', branch, base)
        store(jobs, {**queue, key: branch})


def freeze(root: Path):
    with lock(root / 'work.lock'):
        require(not (root / 'current').exists(), 'complete or retire the current batch first')
        main, _ = slot(root, 'main')
        head = clean(main)
        jobs = root / 'pending.json'
        queue = read(jobs) if jobs.exists() else {}
        for key, branch in queue.items():
            tree = slot(root, key)[0]
            require(git(tree, 'branch', '--show-current') == branch, 'wrong topic branch')
            git(main, 'merge-base', '--is-ancestor', clean(tree), head)
        batch = root / head
        if batch.exists():
            require(not batch.is_symlink() and (batch / 'closed').is_file()
                    and read(batch / 'closed').startswith('retired: '),
                    'cannot replace an existing build')
            # Preserve a retired attempt when the failure was outside the source tree.
            batch.rename(root / f'{head}.retired-{time.time_ns()}')
        batch.mkdir()
        store(batch / 'topics.json', queue)
        store(root / 'current', head)
        store(jobs, {})
        print(batch)


def desktop_tests(output: bytes):
    summaries = re.findall(rb'^test result: ok\. (\d+) passed; 0 failed; (\d+) ignored; '
                           rb'0 measured; 0 filtered out(?:;[^\n]*)?\r?$', output, re.M)
    require(len(summaries) == 1 and output.count(b'test result:') == 1,
            'expected one full, unfiltered firn-app result')
    passed, ignored = map(int, summaries[0])
    require(passed >= 900, 'incomplete firn-app suite')
    return dict(passed=passed, ignored=ignored)


def suite_tests(before: bytes, output: bytes):
    inventory = re.findall(rb'^Ignored tests: \d+/\d+ workspace source, firn-app with rhythm: '
                           rb'macOS (\d+)/\d+, Windows (\d+)/\d+, Linux \d+/\d+\r?$', before, re.M)
    require(len(inventory) == 1, 'missing xtask ignored inventory')
    mac, windows = map(int, inventory[0])
    # The workspace also has a separate ignored firn-sim benchmark.
    blocks = re.split(rb'^ *(?:Running |Doc-tests )', output, flags=re.M)
    app = [block for block in blocks
           if re.match(rb'unittests .*lib\.rs \(.*/firn_app-[\da-f]+\)', block)]
    require(len(app) == 1, 'missing firn-app library test run')
    counts = desktop_tests(app[0])
    require(counts['ignored'] == mac, 'macOS ignored count differs from xtask')
    return dict(counts, windows_expected=windows)


def evidence(batch: Path, step: str, data: bytes, span: list[int]):
    require(b'preflight: skipped' not in data, 'skipped preflight is never a pass')
    start, end = span
    require(0 <= start < end <= len(data), 'missing command output')
    output = data[start:end]
    if step == 'suite':
        return {}, suite_tests(data[:start], output)

    # Device and review adapters attest to a result. Builds also name their files.
    lines = output.splitlines()
    marker = f'PASS {step} {batch.name}'.encode()
    require(lines[-1] == marker and sum(line.startswith(b'PASS ') for line in lines) == 1,
            'missing exact build receipt')
    artifacts = {}
    target = slot(batch.parent, 'package')[1]
    for line in lines:
        if not line.startswith(b'ARTIFACT '):
            continue
        path = Path(os.fsdecode(line[len(b'ARTIFACT '):]))
        require(path.is_absolute() and (path.is_relative_to(batch) or path.is_relative_to(target))
                and path.is_file() and path.resolve() == path and path.stat().st_size,
                f'invalid artifact: {path}')
        require(str(path) not in artifacts, f'duplicate artifact: {path}')
        artifacts[str(path)] = check.digest(path)
    require(artifacts or step not in PRODUCERS, 'missing build artifact')
    counts = {}
    if step == 'cross':
        require(any(Path(path).name == 'Checks.exe' for path in artifacts), 'missing Checks.exe')
    if step == 'win-tests':
        counts = desktop_tests(output)
        # The suite can finish later. Recheck on every use, including both pack gates.
        suite_note = batch / 'suite.ok'
        if suite_note.is_file():
            require(counts['ignored'] == read(suite_note)['tests']['windows_expected'],
                    'Windows ignored count differs from xtask')
    if step == 'sign':
        for package in STEPS[step]:
            originals = read(batch / (package + '.ok'))['artifacts']
            require(not any(Path(path).samefile(file) for path in artifacts for file in originals),
                    'signed copies must be separate')
    return artifacts, counts


def require_steps(batch: Path, steps, checked=None):
    """Bind each pass to the exact receipts used, even for byte-identical rebuilds."""
    if checked is None:
        checked = {}
    for step in steps:
        if step in checked:
            continue
        inputs = require_steps(batch, STEPS[step], checked)
        try:
            receipt = (batch / (step + '.ok')).read_bytes()
            note = json.loads(receipt)
            log = batch / note['log']
            require(log.parent == batch and log.is_file() and not log.is_symlink(),
                    'invalid log path')
            data = log.read_bytes()
            require(note['commit'] == batch.name and note['step'] == step
                    and note['preflight'] == 'verified' and note['inputs'] == inputs
                    and note['digest'] == hashlib.sha256(data).hexdigest(), 'invalid receipt')
            require((note['artifacts'], note['tests']) == evidence(batch, step, data, note['output']),
                    'changed artifacts or results')
        except (OSError, KeyError, TypeError, ValueError) as error:
            raise ValueError(f'missing or stale evidence: {step}') from error
        checked[step] = hashlib.sha256(receipt).hexdigest()
    return {step: checked[step] for step in steps}


def passed(batch: Path, step: str, checked=None):
    try:
        require_steps(batch, [step], checked)
        return True
    except ValueError:
        return False


def artifact(batch, step, name):
    """Resolve one output by its checked receipt, never by a stable path or mtime."""
    require(step in STEPS and Path(name).name == name, 'expected a step and a file name')
    require_steps(batch, [step])
    files = read(batch / (step + '.ok'))['artifacts']
    found = [file for file in files if Path(file).name == name]
    require(len(found) == 1, f'expected one verified {step} output named {name}')
    return found[0]


def guarded(target, cmd):
    # The volume checker's argument parser consumes a bare -- even inside
    # its --exec tail. Quote the complete fixed command as one argument.
    if '--' in cmd:
        cmd = ['/bin/bash', '-c', 'exec ' + shlex.join(cmd)]
    return [*check.guard(target, 16), '--exec', *cmd]


def suite(root, batch, env):
    # No dev overrides in the verification build. The executable includes rhythm.
    env = {**env, **check.profile(batch, Path(env['CARGO_TARGET_DIR'])),
           'FIRN_PREVIEW':'1', 'CARGO_INCREMENTAL':'0'}
    cargo = str(check.CARGO)
    return env, [
        [cargo, 'fmt', '--all', '--', '--check'],
        [cargo, 'run', '--locked', '--offline', '-p', 'xtask', '--', 'ignored'],
        [cargo, 'clippy', '--locked', '--offline', '--workspace', '--all-targets',
         '--features', 'firn-app/rhythm', '--', '-D', 'warnings'],
        [cargo, 'test', '--timings', '--locked', '--offline', '--workspace',
         '--features', 'firn-app/rhythm'],
    ]


def source(root: Path, batch: Path, key: str):
    tree, target = slot(root, key)
    require(clean(tree) == batch.name, f'wrong source at {tree}')
    return tree, target


def run(root: Path, batch: Path, step: str):
    require(step in STEPS, f'unknown phase {step}')
    key = 'main' if step == 'suite' else 'package'
    with lock(batch / (step + '.lock')):
        require(read(root / 'current') == batch.name and not (batch / 'closed').exists(),
                'batch changed or closed')
        tree, target = source(root, batch, key)
        checked = {}
        inputs = require_steps(batch, STEPS[step], checked)
        if 'suite' in checked:
            source(root, batch, 'main')
        require(not passed(batch, step, checked), f'{step} already green for this commit')
        require(check.preflight(target, 16), 'preflight required')
        note = batch / (step + '.ok')
        note.unlink(missing_ok=True)
        env = dict(os.environ, CARGO_TARGET_DIR=str(target), FIRN_PREVIEW='1',
                   FIRN_BATCH=str(batch), FIRN_EXACT=batch.name, FIRN_COMMIT=batch.name[:8])
        if step == 'suite':
            env, commands = suite(root, batch, env)
        else:
            # Local hooks hold device names, signing details and Rex IDs outside Git.
            adapter = root / 'adapters' / step
            require(adapter.is_file() and os.access(adapter, os.X_OK), f'missing {adapter}')
            commands = [[str(adapter)]]
        started = time.monotonic()
        log = batch / f'{step}-{time.time_ns()}.log'
        print(log, flush=True)
        # Cargo names each test binary on stderr. Adapter markers must come from stdout.
        with log.open('xb') as out, tempfile.TemporaryFile(dir=batch) as err:
            for cmd in commands[:-1]:
                sp.run(guarded(target, cmd), env=env, cwd=tree,
                       check=True, stdout=out, stderr=sp.STDOUT)
            start = out.tell()
            try:
                sp.run(guarded(target, commands[-1]), env=env, cwd=tree,
                       check=True, stdout=out, stderr=sp.STDOUT if step == 'suite' else err)
            finally:
                span = [start, out.tell()]
                err.seek(0)
                shutil.copyfileobj(err, out)
        data = log.read_bytes()
        artifacts, counts = evidence(batch, step, data, span)
        require(source(root, batch, key) == (tree, target), 'slot changed during verification')
        if 'suite' in checked:
            source(root, batch, 'main')
        require(read(root / 'current') == batch.name, 'batch changed during verification')
        require(inputs == require_steps(batch, STEPS[step]), 'prerequisites changed during build')
        store(note, dict(commit=batch.name, step=step, log=log.name, output=span, tests=counts,
              digest=hashlib.sha256(data).hexdigest(), preflight='verified',
              artifacts=artifacts, inputs=inputs, elapsed=round(time.monotonic()-started, 3)))


def verify(root: Path, batch: Path):
    proof = require_steps(batch, STEPS)
    for key in ('main', 'package'):
        source(root, batch, key)
    return proof


@contextlib.contextmanager
def locked_batch(root: Path, batch: Path):
    with lock(root / 'work.lock'), contextlib.ExitStack() as locks:
        for step in STEPS:
            locks.enter_context(lock(batch / (step + '.lock')))
        yield


def close(root: Path, batch: Path, why: str):
    with locked_batch(root, batch):
        require(read(root / 'current') == batch.name, 'batch changed')
        if why == 'verified':
            store(batch / 'proof.json', verify(root, batch))
        else:
            require(why.strip(), 'record the reason for retiring this batch')
        store(batch / 'closed', why)
        if why == 'verified':
            store(root / 'last-green', batch.name)
        (root / 'current').unlink()


def soak(root):
    """One headless hour on real h2 sockets. No relay, no scheduler or release credit."""
    tree, target = slot(root, 'main')
    with lock(root / 'soak.lock'):
        head = clean(tree)
        where = root / f'soak-{head}-{time.time_ns()}'
        where.mkdir()
        log = where / 'soak.log'
        print(log, flush=True)
        env = check.profile(where, target)
        env.update(FIRN_COMMIT=head[:8], FIRN_PREVIEW='1', CARGO_INCREMENTAL='0')
        # Release Cargo's cache lock before the hour begins.
        with log.open('xb') as out:
            result = sp.run([*check.guard(target, 10), '--exec', str(check.CARGO), 'test',
                             '--locked', '--offline', '-p', 'firn-app', '--lib', '--features',
                             'rhythm', '--no-run', '--message-format=json-render-diagnostics'],
                            cwd=tree, env=env, check=True, stderr=out, stdout=sp.PIPE)
            files = [json.loads(line) for line in result.stdout.splitlines()
                     if line.startswith(b'{')]
            exe, = [Path(a['executable']) for a in files if a.get('executable')
                    and a['target']['name'] == 'firn_app' and a['profile']['test']]
            require(exe.resolve().is_relative_to(target) and clean(tree) == head, 'source moved')
            binary = check.digest(exe)
            name = 'net::internet::grpc::loopback::silent_both_directions_reseat_without_moving_the_host'
            started = time.monotonic()
            sp.run([exe, '--exact', name, '--nocapture', '--test-threads=1'], cwd=where,
                   env=dict(env, FIRN_PRIVATE_LOOPBACK_SOAK='1'), check=True, timeout=3650,
                   stdout=out, stderr=sp.STDOUT)
        elapsed = time.monotonic() - started
        require(elapsed >= 3600 and check.tests_passed(log.read_text(), 1), 'incomplete soak')
        store(where / 'passed.json', dict(commit=head, binary=binary, seconds=elapsed,
                                         digest=check.digest(log)))


def main(args):
    os.umask(0o077)
    cmd, *params = args or ['status']
    common = Path(git(Path.cwd(), 'rev-parse', '--path-format=absolute', '--git-common-dir'))
    root = common.parent / '.scratch/private-build'
    root.mkdir(exist_ok=True, parents=True)
    if cmd == 'configure':
        config = layout(common, params)
        with lock(root / 'work.lock'):
            require(not (root / 'slots.json').exists(), 'slots already configured')
            store(root / 'slots.json', config)
            (root / 'adapters').mkdir(exist_ok=True)
    elif cmd == 'take':
        open_work(root, *params)
    elif cmd == 'freeze':
        freeze(root)
    elif cmd == 'soak':
        soak(root)
    elif cmd == 'focus':
        key, package, *filters = params
        tree, _ = slot(root,key)
        with lock(root / (key + '.lock')):
            state = root / key
            state.mkdir(exist_ok=True)
            check.focus(tree, state, package, filters)
    else:
        batch = root / read(root / 'current') if (root / 'current').exists() else None
        if cmd == 'status':
            for key, (tree, _) in read(root / 'slots.json').items():
                print(key, git(Path(tree),'branch','--show-current'), tree)
            if (root / 'pending.json').exists():
                print('waiting', read(root / 'pending.json'))
            if not batch:
                return
            checked = {}
            print(batch, 'passed', [s for s in STEPS if passed(batch, s, checked)])
            return
        if cmd == 'verify':
            if not batch:
                require((root / 'last-green').exists(), 'no verified batch')
                batch = root / read(root / 'last-green')
            with locked_batch(root, batch):
                proof = verify(root, batch)
                if (root / 'current').exists():
                    require(read(root / 'current') == batch.name
                            and not (batch / 'closed').exists(), 'batch changed')
                else:
                    require(read(root / 'last-green') == batch.name
                            and read(batch / 'closed') == 'verified'
                            and read(batch / 'proof.json') == proof, 'stale closed proof')
            print(batch.name, 'ready for private installation')
            return
        require(batch, 'no frozen candidate')
        if cmd == 'artifact':
            require(batch.name == os.environ.get('FIRN_EXACT', batch.name), 'batch changed')
            print(artifact(batch, *params))
        elif cmd == 'run':
            run(root,batch,*params)
        elif cmd == 'finish':
            close(root,batch,'verified')
        elif cmd == 'retire':
            reason, = params
            close(root,batch,'retired: '+reason)
        else:
            raise ValueError('commands: configure, take, focus, soak, freeze, run, artifact, verify, finish, retire, status')


if __name__ == '__main__':
    try:
        main(sys.argv[1:])
    except (OSError, ValueError, KeyError, sp.CalledProcessError) as error:
        sys.exit(f'preview: {error}')
