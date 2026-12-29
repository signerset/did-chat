"""Release notices from the locked Linux CLI graph. Uses the local Cargo cache."""
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[1]
GUIDES = ('SKILL.md', 'TROUBLESHOOTING.md', 'skills/key-chat-wake/SKILL.md')
LICENSES = ROOT / 'cli/licenses'
TARGET = 'x86_64-unknown-linux-gnu'
REGISTRY = 'registry+https://github.com/rust-lang/crates.io-index'
NOTICES = 'THIRD_PARTY_NOTICES.txt'
RUST = 'RUST-COPYRIGHT.html'
MPL = 'MPL-SOURCES'
# Match legal documents, including nested notices in vendored native libraries.
LEGAL = re.compile(r'(licen[cs]e|unlicense|copying|copyright|notice|authors|patents|attribution)'
                   r'([_-][\w.+-]+)?(\.txt|\.md|\.rst)?$', re.I)


def cargo(*args):
    return subprocess.check_output(['cargo', *args], cwd=ROOT, text=True)


def packages():
    # Metadata supplies source locations. cargo tree selects the actual CLI feature
    # set, including build tools and proc macros but excluding dev and FFI roots.
    metadata = json.loads(cargo('metadata', '--locked', '--format-version=1',
                                '--filter-platform', TARGET))
    tree = cargo('tree', '--locked', '--target', TARGET, '--no-default-features',
                 '-p', 'key-chat', '--edges', 'normal,build', '--prefix', 'none',
                 '--format', '{p}')
    wanted = {tuple(line.split()[:2]) for line in tree.splitlines()}
    selected = [p for p in metadata['packages'] if (p['name'], 'v' + p['version']) in wanted]
    if not wanted or len(selected) != len(wanted):
        raise ValueError('Unresolved or ambiguous CLI dependency graph')
    provider = ROOT.parent / 'did-root-auth'
    local = {'key-chat': ROOT / 'cli', 'did-chat-core': ROOT / 'core',
             'did-sig': provider / 'crates/did-sig',
             'did-login-client': provider / 'crates/did-login-client'}
    registry = {}
    for p in selected:
        name = p['name']
        if p['source'] is None:
            if (Path(p['manifest_path']).parent != local.pop(name, None)
                    or p['license'] != 'Apache-2.0'):
                raise ValueError(f'Unreviewed local dependency or license: {name}')
        elif p['source'] == REGISTRY and p['license']:
            registry[f"{name}-{p['version']}"] = p
        else:
            raise ValueError(f'Unreviewed source or missing license: {name}')
    if local or not registry:
        raise ValueError('Missing expected CLI dependencies')
    return dict(sorted(registry.items()))


def inventory(deps):
    return ''.join(f"{name}  {p['license']}\n" for name, p in deps.items())


def locked_checksums():
    # Cargo has already validated the lock with --locked. Read only the canonical
    # crates.io package headers in Cargo.lock v4. A missing match stops packaging.
    lock = (ROOT / 'Cargo.lock').read_text(encoding='utf-8')
    pattern = (r'^\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\n'
               + re.escape(f'source = "{REGISTRY}"') + r'\nchecksum = "([0-9a-f]{64})"$')
    return {f'{n}-{v}': sha for n, v, sha in re.findall(pattern, lock, re.M)}


def archive_path(folder):
    # Cargo's default registry/src/<index>/<crate> and registry/cache/<index>.
    if folder.parent.parent.name != 'src':
        raise ValueError('Use a regular Cargo registry cache for the release')
    return folder.parents[2] / 'cache' / folder.parent.name / (folder.name + '.crate')


def read_crate(name, package, expected, supplement):
    folder = Path(package['manifest_path']).parent
    archive = archive_path(folder).read_bytes()
    if folder.name != name or hashlib.sha256(archive).hexdigest() != expected:
        raise ValueError(f'Archive does not match Cargo.lock: {name}')
    texts = {}
    mpl = 'MPL-' in package['license']
    with tarfile.open(fileobj=io.BytesIO(archive), mode='r:gz') as crate:
        for entry in crate:
            if not entry.isfile():
                continue
            relative = Path(entry.name).relative_to(name)
            if '..' in relative.parts:
                raise ValueError(f'Invalid archive path: {name}')
            # The bundled SQLite build does not include SQLCipher.
            if package['name'] == 'libsqlite3-sys' and relative.parts[0] == 'sqlcipher':
                continue
            notice = LEGAL.fullmatch(relative.name) or str(relative) == package['license_file']
            if not (notice or mpl or (supplement and relative.name == '.cargo_vcs_info.json')):
                continue
            data = crate.extractfile(entry).read()
            if mpl and (folder / relative).read_bytes() != data:
                raise ValueError(f'MPL sources differ from the locked archive: {entry.name}')
            if notice:
                texts[str(relative)] = data.decode('utf-8')
            if supplement and relative.name == '.cargo_vcs_info.json':
                filename, revision = supplement
                if json.loads(data)['git']['sha1'] != revision:
                    raise ValueError(f'Review upstream notice for {name}')
                file = ROOT / 'LICENSE' if filename == 'LICENSE' else LICENSES / filename
                texts['supplement/' + filename] = file.read_text(encoding='utf-8')
    if supplement:
        licensed = 'supplement/' + supplement[0] in texts
    elif package['license_file']:
        licensed = package['license_file'] in texts
    else:
        licensed = any(re.match(r'(un)?licen[cs]e|copying', key, re.I) for key in texts)
    if not licensed or any(not text.strip() for text in texts.values()):
        raise ValueError(f'Missing license text for {name}')
    return texts, archive if mpl else None


def generate():
    deps = packages()
    if inventory(deps) != (LICENSES / 'reviewed.txt').read_text(encoding='utf-8'):
        raise ValueError('CLI dependencies changed. Review python3 scripts/cli_licenses.py --inventory')
    checksums = locked_checksums()
    extra = json.loads((LICENSES / 'supplements.json').read_text(encoding='utf-8'))
    if extra.keys() - deps.keys():
        raise ValueError('Stale CLI license supplements')
    provider = ROOT.parent / 'did-root-auth'
    apache = (ROOT / 'LICENSE').read_bytes()
    if (provider / 'LICENSE').read_bytes() != apache:
        raise ValueError('Check the pinned did-root-auth license')
    sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
    rust = (sysroot / 'share/doc/rust/COPYRIGHT-library.html').read_bytes()
    if b'Rust Standard Library' not in rust:
        raise ValueError('Missing Rust standard library notices')
    files = {'LICENSE': apache, RUST: rust}
    index = [
        'Key Chat third-party notices', '',
        'The Linux CLI build includes the local Apache-2.0 components did-chat-core,',
        'did-login-client and did-sig. See LICENSE. The signature implementation',
        'in did-sig includes a modified port of MPAS HTTP signature code.',
        'SQLite is dedicated to the public domain (https://sqlite.org/copyright.html).',
        'The Rust standard library notices are in ' + RUST + '.', '',
        'The following inventory includes build dependencies. Each numbered text',
        'appears in full below. Original licenses and attribution remain in effect.', '',
        'Mozilla Public License source access',
        'The complete, unmodified sources of the MPL components are included under',
        'the MPL in MPL-SOURCES/. Each .crate is a gzip-compressed tar archive.',
        'Extract it with tar -xzf followed by the path shown below. See the included',
        'MPL text and https://www.mozilla.org/MPL/2.0/.', ''
    ]
    # Identical texts are shared, including full copyright and permission notices.
    ids = {}
    def reference(text):
        return str(ids.setdefault(text, len(ids) + 1))
    mpas = (provider / 'conformance/signatures/MPAS-LICENSE').read_text(encoding='utf-8')
    if not mpas.strip():
        raise ValueError('Missing MPAS attribution')
    index.append('MPAS signature port (Apache-2.0) [' + reference(mpas) + ']')
    for name, p in deps.items():
        if name not in checksums:
            raise ValueError(f'No crates.io checksum for {name} in Cargo.lock')
        checksum = checksums[name]
        terms, archive = read_crate(name, p, checksum, extra.get(name))
        index.append(f"\n{name}  {p['license']}")
        for filename, text in sorted(terms.items()):
            index.append(f'  {filename} [{reference(text)}]')
        if archive:
            filename = f'{MPL}/{name}.crate'
            files[filename] = archive
            index.append(f'  Source {filename}  SHA-256 {checksum}')
    for text, number in ids.items():
        index.extend(['', f'===== [{number}] =====', text])
    files[NOTICES] = ('\n'.join(index) + '\n').encode('utf-8')
    return files


def verify_tarball(tarball, files):
    with tarfile.open(tarball, 'r:gz') as package:
        entries = package.getmembers()
        names = {entry.name for entry in entries}
        expected = {'package/' + name for name in files}
        expected.update({'package/' + name for name in
                         ('package.json', 'README.md', *GUIDES, 'run.cjs', 'SHA256SUMS', 'bin/key-chat')})
        if len(names) != len(entries) or names != expected or not all(e.isfile() for e in entries):
            raise ValueError('Unexpected or missing release files: ' + repr(sorted(names ^ expected)))
        for name in GUIDES:
            source = (ROOT / 'cli' / name).read_bytes()
            if not source or package.extractfile('package/' + name).read() != source:
                raise ValueError(f'Incorrect packaged guide: {name}')
        for name, data in files.items():
            if package.extractfile('package/' + name).read() != data:
                raise ValueError(f'Incorrect packaged license material: {name}')


if __name__ == '__main__':
    if sys.argv[1:] == ['--inventory']:
        sys.stdout.write(inventory(packages()))
    elif len(sys.argv) == 3 and sys.argv[1] == '--verify':
        verify_tarball(sys.argv[2], generate())
        print('Verified package contents, notices and corresponding sources')
    else:
        sys.exit('Usage: python3 scripts/cli_licenses.py --inventory | --verify TARBALL')
