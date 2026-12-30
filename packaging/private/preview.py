"""Manual, local private builds. The public release and Git refs are outside this tool."""
from __future__ import annotations

import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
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
    'win-remote': ('windows',),
}
GREEN = tuple(STEPS)
STEPS.update({'pack-mac': GREEN, 'pack-win': GREEN, 'sign': ('pack-mac', 'pack-win')})
ADAPTERS = set(STEPS) - {'suite'}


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
    require((tree / 'target').resolve(strict=True) == target, f'wrong target in {key}')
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
        batch.mkdir()
        store(batch / 'topics.json', queue)
        store(root / 'current', head)
        store(jobs, {})
        print(batch)


def passed(batch: Path, step: str):
    note = batch / (step + '.ok')
    if not note.is_file():
        return False
    data = read(note)
    log = batch / data['log']
    return (data['commit'] == batch.name and data['step'] == step
            and data['preflight'] == 'verified' and log.is_file()
            and data['digest'] == hashlib.sha256(log.read_bytes()).hexdigest())


def require_steps(batch, steps):
    missing = [step for step in steps if not passed(batch, step)]
    require(not missing, 'missing or stale evidence: ' + ', '.join(missing))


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


def run(root: Path, batch: Path, step: str):
    require(step in STEPS, f'unknown phase {step}')
    require_steps(batch, STEPS[step])
    tree, target = slot(root, 'package' if step != 'suite' else 'main')
    require(clean(tree) == batch.name, f'wrong source at {tree}')
    with lock(batch / (step + '.lock')):
        require(not passed(batch, step), f'{step} already green for this commit')
        require(not (batch / 'closed').exists(), 'batch closed')
        check.preflight(target, 16)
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
        with log.open('xb') as out:
            for cmd in commands:
                sp.run([*check.guard(target,16), '--exec', *cmd], env=env, cwd=tree,
                       check=True, stdout=out, stderr=sp.STDOUT)
        data = log.read_bytes()
        require(b'preflight: skipped' not in data, 'skipped preflight is never a pass')
        if step in ADAPTERS:
            marker = f'PASS {step} {batch.name}'.encode()
            require(data.splitlines().count(marker) == 1, 'missing exact build receipt')
        else:
            require(b'test result: ok.' in data, 'no suite results')
        require(clean(tree) == batch.name, 'source changed during verification')
        require(read(root / 'current') == batch.name, 'batch changed during verification')
        require_steps(batch, STEPS[step])
        store(batch / (step + '.ok'), dict(commit=batch.name, step=step, log=log.name,
              digest=hashlib.sha256(data).hexdigest(), preflight='verified',
              elapsed=round(time.monotonic()-started,3)))


def close(root: Path, batch: Path, why: str):
    with lock(root / 'work.lock'), contextlib.ExitStack() as locks:
        for step in STEPS:
            locks.enter_context(lock(batch / (step + '.lock')))
        require(read(root / 'current') == batch.name, 'batch changed')
        if why == 'verified':
            require_steps(batch, STEPS)
            store(root / 'last-green', batch.name)
        else:
            require(why.strip(), 'record the reason for retiring this batch')
        store(batch / 'closed', why)
        (root / 'current').unlink()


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
            print(batch, 'passed', [s for s in STEPS if passed(batch,s)])
            return
        require(batch, 'no frozen candidate')
        if cmd == 'run':
            run(root,batch,*params)
        elif cmd == 'verify':
            require_steps(batch,STEPS)
            print(batch.name, 'ready for private installation')
        elif cmd == 'finish':
            close(root,batch,'verified')
        elif cmd == 'retire':
            reason, = params
            close(root,batch,'retired: '+reason)
        else:
            raise ValueError('commands: configure, take, focus, freeze, run, verify, finish, retire, status')


if __name__ == '__main__':
    try:
        main(sys.argv[1:])
    except (OSError, ValueError, KeyError, sp.CalledProcessError) as error:
        sys.exit(f'preview: {error}')
