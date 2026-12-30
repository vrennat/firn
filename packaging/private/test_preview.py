"""Offline checks for the private build ledger, using only disposable slots."""
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import shlex
import subprocess as sp
import tempfile
import unittest
from unittest.mock import patch

import check
import preview

HEAD = 'a' * 40
OK = 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
INVENTORY = ('Ignored tests: 63/63 workspace source, firn-app with rhythm: '
             'macOS 61/61, Windows 62/62, Linux 59/59\n')
APP = '     Running unittests src/lib.rs (/target dir/debug/deps/firn_app-abcd123)\n'
WIN = OK.replace('1 passed', '1040 passed').replace('0 ignored', '62 ignored')
MAC = APP + WIN.replace('62 ignored', '61 ignored')
UNREADABLE = ("Command '['/usr/sbin/diskutil', 'info', '-plist', 'test-volume']' "
              "returned non-zero exit status 1.")


class Temporary(unittest.TestCase):
    def setUp(self):
        scratch = Path(__file__).resolve().parents[2] / '.scratch'
        scratch.mkdir(exist_ok=True)
        tmp = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.addCleanup(os.umask, os.umask(0o077))
        quiet = redirect_stdout(io.StringIO())
        quiet.__enter__()
        self.addCleanup(quiet.__exit__, None, None, None)

    def replace(self, module, name, **options):
        swap = patch.object(module, name, **options)
        self.addCleanup(swap.stop)
        return swap.start()


class Build(Temporary):
    def setUp(self):
        super().setUp()
        self.root = self.base / '.scratch/private-build'
        self.head = {}
        self.dirty = set()
        self.calls = []
        self.output = {}
        self.errors = {}
        self.mutate = None
        self.replace(preview, 'git', side_effect=self.git)
        self.preflight = self.replace(check, 'preflight', return_value=True)
        self.replace(sp, 'run', side_effect=self.command)
        self.trees = {}
        for key in preview.SLOTS:
            tree = self.trees[key] = self.base / key
            tree.mkdir()
            (tree / '.git').touch()
            target = self.base / ('target ' + key)
            target.mkdir()
            (tree / 'target').symlink_to(target)
            self.head[tree] = HEAD
        preview.main(['configure', *map(str, self.trees.values())])
        for step in preview.ADAPTERS:
            hook = self.root / 'adapters' / step
            hook.touch(mode=0o700)
        self.batch = self.root / HEAD

    def git(self, tree, *args):
        if args[0] == 'status':
            return ' M changed' if tree in self.dirty else ''
        if args[0] == 'rev-parse':
            if args[-1] == '--git-common-dir':
                return str(self.base / '.git')
            return str(tree) if args[-1] == '--show-toplevel' else self.head[tree]
        if args[0] in ('check-ref-format', 'switch'):
            return ''
        self.fail(args)

    def artifact(self, step):
        if step == 'cross':
            return self.batch / 'Checks.exe'
        folder = self.base / 'target package' if step in ('mac', 'windows') else self.batch
        return folder / (step + ' build')

    def command(self, args, *, stdout, stderr, env, **kwargs):
        self.assertEqual(env['FIRN_BATCH'], str(self.batch))
        self.assertEqual(env['FIRN_EXACT'], HEAD)
        cmd = args[args.index('--exec') + 1:]
        self.assertNotIn('--', cmd)
        if cmd[:2] == ['/bin/bash', '-c']:
            cmd = shlex.split(cmd[2])[1:]
        if cmd[0] == str(check.CARGO):
            if cmd[1] == 'run':
                stdout.write(self.output.get('inventory', INVENTORY).encode())
            if cmd[1] == 'test':
                stdout.write(self.output.get('suite', MAC).encode())
                self.calls.append('suite')
            return
        step = Path(cmd[0]).name
        self.calls.append(step)
        text = WIN if step == 'win-tests' else ''
        if step in ('cross', 'mac', 'windows', 'pack-mac', 'pack-win', 'sign'):
            file = self.artifact(step)
            file.write_bytes(b'stable')
            text = f'ARTIFACT {file}\n'
        stdout.write(self.output.get(step, text + f'PASS {step} {HEAD}\n').encode())
        if step in self.errors:
            stderr.write(self.errors[step].encode())
        if self.mutate:
            self.mutate()

    def reject(self, *args):
        with self.assertRaises(ValueError):
            preview.main(args)

    def green(self, until=None):
        preview.main(['freeze'])
        for step in preview.STEPS:
            if step == until:
                break
            preview.main(['run', step])

    def test_once_and_closed_proof(self):
        self.green()
        preview.main(['verify'])
        for step in preview.STEPS:
            self.reject('run', step)
        self.assertEqual(self.calls, list(preview.STEPS))
        preview.main(['finish'])
        preview.main(['verify'])
        proof = self.batch / 'proof.json'
        saved = preview.read(proof)
        preview.store(proof, {})
        self.reject('verify')
        preview.store(proof, saved)
        self.artifact('sign').write_bytes(b'changed')
        self.reject('verify')

    def test_retries_resolve_only_the_checked_artifact(self):
        self.green('review')
        self.assertEqual(preview.artifact(self.batch, 'cross', 'Checks.exe'),
                         str(self.artifact('cross')))
        with self.assertRaises(ValueError):
            preview.artifact(self.batch, 'cross', 'other.exe')
        self.artifact('cross').write_bytes(b'unverified')
        with self.assertRaises(ValueError):
            preview.artifact(self.batch, 'cross', 'Checks.exe')
        preview.main(['retire', 'interrupted scenario'])
        preview.main(['freeze'])
        self.assertFalse(preview.passed(self.batch, 'cross'))
        prior, = self.root.glob(HEAD + '.retired-*')
        self.assertEqual((prior / 'Checks.exe').read_bytes(), b'unverified')
        preview.main(['run', 'cross'])
        self.assertTrue(preview.passed(self.batch, 'cross'))

    def test_missing_file_or_bad_receipt(self):
        preview.main(['freeze'])
        marker = f'PASS mac {HEAD}\n'
        file = f"ARTIFACT {self.artifact('mac')}\n"
        (self.batch / 'escape').symlink_to(self.root / 'slots.json')
        for message in (marker, file + marker * 2, 'ARTIFACT relative\n' + marker,
                        f'ARTIFACT {self.batch}/missing\n' + marker,
                        f'ARTIFACT {self.batch}/escape\n' + marker,
                        f'ARTIFACT {self.root}/slots.json\n' + marker,
                        file + marker.replace(HEAD, HEAD[:8]), marker + file,
                        'preflight: skipped (sandbox)\n' + file + marker):
            with self.subTest(message=message), self.assertRaises(ValueError):
                self.output['mac'] = message
                preview.main(['run', 'mac'])

    def test_stderr_is_not_a_receipt(self):
        preview.main(['freeze'])
        self.errors['review'] = f'PASS review {HEAD}\n'
        self.output['review'] = 'review started\n'
        self.reject('run', 'review')
        self.output.clear()
        self.errors['review'] = 'preflight: skipped (sandbox)\n'
        self.reject('run', 'review')

    def test_all_outputs_and_source_must_remain_valid(self):
        preview.main(['freeze'])
        extra = self.batch / 'second output'
        extra.write_bytes(b'other')
        self.output['mac'] = f"ARTIFACT {self.artifact('mac')}\nARTIFACT {extra}\nPASS mac {HEAD}\n"
        preview.main(['run', 'mac'])
        extra.unlink()
        self.reject('run', 'mac-local')
        self.assertEqual(self.calls, ['mac'])
        self.mutate = lambda: self.dirty.add(self.trees['package'])
        self.reject('run', 'windows')
        self.assertFalse(preview.passed(self.batch, 'windows'))

    def test_sign_after_source_or_input_changes(self):
        self.green(until='sign')
        self.dirty.add(self.trees['main'])
        self.reject('run', 'sign')
        self.assertNotIn('sign', self.calls)
        self.dirty.clear()
        self.output['sign'] = f"ARTIFACT {self.artifact('pack-mac')}\nPASS sign {HEAD}\n"
        self.reject('run', 'sign')
        self.output.clear()
        self.mutate = lambda: self.artifact('pack-win').write_bytes(b'changed')
        self.reject('run', 'sign')
        self.assertFalse((self.batch / 'sign.ok').exists())

    def test_invalidate_dependents_after_replacing_parent(self):
        self.green()
        self.artifact('mac').unlink()
        self.assertFalse(preview.passed(self.batch, 'sign'))
        preview.main(['run', 'mac'])
        self.assertFalse(preview.passed(self.batch, 'mac-remote'))
        self.assertTrue(preview.passed(self.batch, 'windows'))
        self.reject('run', 'sign')
        self.reject('finish')
        for step in ('mac-local', 'mac-remote', 'pack-mac', 'pack-win', 'sign'):
            preview.main(['run', step])
        preview.main(['verify'])

    def test_stale_upstream_log_and_source(self):
        self.green()
        for key in ('main', 'package'):
            tree = self.trees[key]
            self.dirty.add(tree)
            self.reject('verify')
            self.dirty.clear()
            self.head[tree] = 'b' * 40
            self.reject('finish')
            self.head[tree] = HEAD
        receipt = preview.read(self.batch / 'suite.ok')
        preview.store(self.batch / 'suite.ok', dict(receipt, preflight='skipped'))
        self.reject('verify')
        preview.store(self.batch / 'suite.ok', receipt)
        (self.batch / receipt['log']).write_bytes(b'replaced')
        self.assertFalse(preview.passed(self.batch, 'sign'))
        preview.main(['run', 'suite'])
        self.assertFalse(preview.passed(self.batch, 'pack-mac'))

    def test_blocked_before_build(self):
        preview.main(['freeze'])
        self.reject('freeze')
        for step in ('mac-local', 'pack-win', 'sign'):
            self.reject('run', step)
        self.preflight.return_value = False
        self.reject('run', 'suite')
        self.assertEqual(self.calls, [])

    def test_desktop_summaries_and_inventory(self):
        preview.main(['freeze'])
        self.output['inventory'] = ''
        self.reject('run', 'suite')
        self.output.clear()
        for bad in (OK, MAC.replace('1040 passed', '0 passed'), MAC.replace('61 ignored', '62 ignored'),
                    MAC.replace('0 filtered', '4 filtered'), MAC.replace(APP, '')):
            self.output['suite'] = bad
            self.reject('run', 'suite')
        # Workspace summaries for other crates have their own counts.
        self.output['suite'] = MAC + '    Running unittests src/lib.rs (deps/firn_sim-dead)\n' + OK
        preview.main(['run', 'suite'])
        preview.main(['run', 'windows'])
        self.reject('run', 'win-tests')
        self.output['cross'] = f"ARTIFACT {self.artifact('windows')}\nPASS cross {HEAD}\n"
        self.reject('run', 'cross')
        self.output.clear()
        preview.main(['run', 'cross'])
        for bad in ('', WIN * 2, WIN.replace('1040 passed', '1 passed'),
                    WIN.replace('62 ignored', '61 ignored'), WIN.replace('0 filtered', '2 filtered')):
            self.output['win-tests'] = bad + f'PASS win-tests {HEAD}\n'
            self.reject('run', 'win-tests')

    def test_windows_tests_overlap_game_build_but_both_are_required(self):
        preview.main(['freeze'])
        preview.main(['run', 'cross'])
        preview.main(['run', 'win-tests'])
        self.reject('run', 'win-remote')
        for step in preview.GREEN:
            if step not in ('cross', 'win-tests', 'win-remote'):
                preview.main(['run', step])
        self.reject('run', 'pack-win')
        self.reject('run', 'pack-mac')
        preview.main(['run', 'win-remote'])
        preview.main(['run', 'pack-win'])
        self.artifact('windows').unlink()
        self.assertFalse(preview.passed(self.batch, 'win-remote'))
        self.assertTrue(preview.passed(self.batch, 'win-tests'))
        self.assertFalse(preview.passed(self.batch, 'pack-win'))

    def test_parallel_windows_count_checked_before_packaging(self):
        preview.main(['freeze'])
        self.output['win-tests'] = WIN.replace('62 ignored', '61 ignored') + f'PASS win-tests {HEAD}\n'
        for step in (*preview.GREEN[1:], 'suite'):
            preview.main(['run', step])
        self.reject('run', 'pack-win')
        self.output.clear()
        preview.main(['run', 'win-tests'])
        preview.main(['run', 'pack-win'])
        self.artifact('cross').unlink()
        self.assertFalse(preview.passed(self.batch, 'win-tests'))

    def test_slots_and_wip(self):
        preview.main(['take', 'client', 'work/client'])
        for key, branch in [('main', 'work/other'), ('client', 'work/other'),
                            ('checks', 'work/client'), ('terrain', 'bad')]:
            self.reject('take', key, branch)
        tree = self.trees['checks']
        (tree / 'target').unlink()
        (tree / 'target').symlink_to(self.base / 'target main')
        with self.assertRaises(ValueError):
            preview.slot(self.root, 'checks')
        with self.assertRaises(ValueError):
            preview.layout(self.base / '.git', list(self.trees.values()))


def listing(size):
    names = ''.join(f'tests::a_test_{i}: test\n' for i in range(size))
    return sp.CompletedProcess([], 0, names + f'\n{size} test{"s" if size != 1 else ""}, 0 benchmarks\n')


class Focus(Temporary):
    def setUp(self):
        super().setUp()
        self.target = self.base / 'target'
        self.target.mkdir()
        self.exe = self.target / 'warm'
        self.exe.write_bytes(b'executable')
        self.run_cmd = self.replace(sp, 'run')

    def test_shared_fingerprints(self):
        files = ['Cargo.lock', 'crates/firn-sim/src/lib.rs', 'packaging/macos/Info.plist',
                 'data/settings.ron', 'assets/sound.wav']

        def tracked(args, cwd):
            paths = args[args.index('--') + 1:]
            return b''.join(os.fsencode(f) + b'\0' for f in files
                            if any(Path(f).is_relative_to(path) for path in paths))

        self.replace(sp, 'check_output', side_effect=tracked)
        for file in files:
            path = self.base / file
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_text('first')
        for package, dependencies in [('firn-app', False), (check.CORE, True)]:
            before = check.fingerprint(self.base, package, dependencies=dependencies)
            for file in files:
                path = self.base / file
                path.write_text('changed')
                with self.subTest(package=package, file=file):
                    self.assertNotEqual(before, check.fingerprint(
                        self.base, package, dependencies=dependencies))
                path.write_text('first')

    def test_warm_selection_is_bounded_before_execution(self):
        probe = self.replace(check, 'preflight', return_value=True)
        self.replace(check, 'fingerprint', return_value='source')
        self.replace(check, 'compile_tests', return_value={'test': str(self.exe)})
        self.run_cmd.return_value = sp.CompletedProcess([], 0, OK)

        def focus(filters):
            check.focus(self.base, self.base, 'firn-app', filters)

        focus([])
        probe.return_value = False
        self.run_cmd.reset_mock()
        for filters in ([], [''], ['a_test', '  ']):
            with self.subTest(filters=filters), self.assertRaises(ValueError):
                focus(filters)
        self.run_cmd.assert_not_called()
        for result in (listing(0), listing(65), sp.CompletedProcess([], 1, listing(1).stdout),
                       sp.CompletedProcess([], 0, '1 test, 0 benchmarks\n'),
                       sp.CompletedProcess([], 0, 'tests::a_test: test\n')):
            self.run_cmd.reset_mock()
            self.run_cmd.return_value = result
            with self.subTest(result=result.stdout[:20]), self.assertRaises(ValueError):
                focus(['a_test'])
            self.run_cmd.assert_called_once()
            self.assertIn('--list', self.run_cmd.call_args.args[0])
        self.run_cmd.side_effect = [listing(1)]
        with self.assertRaises(ValueError):
            focus(['a_test', 'absent'])
        self.run_cmd.side_effect = [listing(2), sp.CompletedProcess([], 0, OK)]
        with self.assertRaises(ValueError):
            focus(['a_test'])
        result = sp.CompletedProcess([], 0, OK.replace('1 passed', '64 passed'))
        self.run_cmd.side_effect = [listing(64), result]
        focus(['a_test'])
        command = self.run_cmd.call_args.args[0]
        self.assertIn('--exact', command)
        self.assertIn('tests::a_test_63', command)

    def test_preflight(self):
        def report(reason, free=None):
            data = dict(volume='External', healthy=False, free_bytes=free, reason=reason)
            self.run_cmd.return_value = sp.CompletedProcess([], 75, json.dumps({'volumes': [data]}))

        good = dict(volume='External', healthy=True, free_bytes=116 * 2**30, reason='ok')
        self.run_cmd.return_value = sp.CompletedProcess([], 0, json.dumps({'volumes': [good]}))
        self.assertTrue(check.preflight(self.target, 16))
        for reason in ("[Errno 13] Permission denied: '/usr/sbin/diskutil'", UNREADABLE):
            report(reason)
            self.assertFalse(check.preflight(self.target, 10, focused=True))
        with self.assertRaises(ValueError):
            check.preflight(self.target, 16)
        for message in ('unmounted', 'insufficient space', '/usr/sbin/diskutil: low space'):
            report(message)
            with self.assertRaises(ValueError):
                check.preflight(self.target, 10, focused=True)
        report(UNREADABLE, 10)
        with self.assertRaises(ValueError):
            check.preflight(self.target, 10, focused=True)

    def test_warm_dependencies_and_changed_source(self):
        build = dict(test=str(self.exe), search=[])
        for key in ('glam', 'firn_sim'):
            file = self.target / key
            file.write_bytes(b'library')
            build[key] = str(file)
        probe = self.replace(check, 'preflight', return_value=True)
        source = self.replace(check, 'fingerprint', return_value='before')
        self.replace(check, 'compile_tests', return_value=build)
        self.run_cmd.return_value = sp.CompletedProcess([], 0, OK)
        check.focus(self.base, self.base, check.CORE, [])
        probe.return_value = False
        Path(build['glam']).write_bytes(b'changed')
        with self.assertRaises(ValueError):
            check.focus(self.base, self.base, check.CORE, [])
        self.run_cmd.assert_called_once()
        Path(build['glam']).write_bytes(b'library')
        # The small Afterglow suite can run in full, still with a bounded list.
        self.run_cmd.side_effect = [sp.CompletedProcess([], 0), listing(39),
                                    sp.CompletedProcess([], 0, OK.replace('1 passed', '39 passed'))]
        check.focus(self.base, self.base, check.CORE, [])
        self.run_cmd.side_effect = None
        probe.return_value = True
        source.side_effect = ['before', 'deps', 'before', 'after']
        with self.assertRaises(ValueError):
            check.focus(self.base, self.base, check.CORE, [])

    def test_filter_and_warm_binary(self):
        probe = self.replace(check, 'preflight', return_value=True)
        source = self.replace(check, 'fingerprint', return_value='source')
        build = self.replace(check, 'compile_tests', return_value={'test': str(self.exe)})

        def focus():
            check.focus(self.base, self.base, 'firn-app', ['a_test'])

        for output in (OK.replace('1 passed', '0 passed'), 'test result: ok.', OK * 2):
            self.run_cmd.return_value = sp.CompletedProcess([], 0, output)
            with self.assertRaises(ValueError):
                focus()
        self.run_cmd.return_value = sp.CompletedProcess([], 0, OK)
        focus()
        probe.return_value = False
        build.reset_mock()
        self.run_cmd.side_effect = [listing(1), sp.CompletedProcess([], 0, OK)]
        focus()
        source.return_value = 'different'
        with self.assertRaises(ValueError):
            focus()
        source.return_value = 'source'
        self.exe.write_bytes(b'changed')
        with self.assertRaises(ValueError):
            focus()
        build.assert_not_called()


if __name__ == '__main__':
    unittest.main()
