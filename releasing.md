# Making a release

All the crates share one version number, and one zip holds all three plugins. These steps
use v0.4.0 as the example.

## 1. Prepare

Start from an up-to-date `main` with nothing uncommitted, on a new branch:

```sh
git checkout main && git pull
git checkout -b release-v0.4.0
```

Check that the READMEs, [user manual](/johnwave/docs/user_manual.md), screenshots and
[install guide](/install.md) match the plugins. To see what has changed since the last
release:

```sh
git fetch --tags
git log --oneline v0.3.0..main
```

## 2. Bump the version

Change `version` in all five `Cargo.toml` files: `johnwave`, `johnverb`, `johncoder`,
`shared` and `xtask`. Then update `Cargo.lock`, run the tests and commit:

```sh
cargo update --workspace --offline
cargo test --locked
git commit -am "bump to v0.4.0"
```

## 3. Build

This needs both Mac targets (one-time setup:
`rustup target add aarch64-apple-darwin x86_64-apple-darwin`).

```sh
cargo xtask bundle-universal -p johnwave -p johnverb -p johncoder --release --locked
```

Check that each bundle has both architectures and a valid signature:

```sh
cd target/bundled
for p in johnwave johnverb johncoder; do
  for x in vst3 clap; do
    lipo -archs $p.$x/Contents/MacOS/$p    # x86_64 arm64
    codesign --verify --strict $p.$x       # prints nothing if it's fine
  done
done
```

The signatures are ad hoc, not from an Apple Developer certificate, which is why the
install guide has a quarantine step. Finder shows the plugins as version 1.0.0, because the
build tool writes that into every bundle.

## 4. Zip

Still in `target/bundled`:

```sh
zip -qry -X johnwave-v0.4.0-universal.zip john*.vst3 john*.clap -x '*.DS_Store'
cd ../..
```

## 5. Write the release notes

Follow the [earlier releases](https://github.com/johnclary/johnwave/releases): a section for
each plugin, then **Upgrading**, which says whether existing projects will sound the same.

Look out for changes that break saved projects or automation:

- Never change a parameter's `#[id]`, or an enum choice's. Saved projects use them.
- Adding or reordering an enum's choices keeps saved settings, but can shift recorded
  automation onto a different choice. If you do it, say so in the notes.

## 6. Test

Install from the zip, not from the build folder, and check in Ableton that:

- all three plugins load and make sound
- a project saved with the last release opens and sounds the same
- the new features work, and are still there after saving and reopening

If anything needs fixing, commit the fix and repeat from step 3.

## 7. Publish

```sh
git checkout main
git merge --ff-only release-v0.4.0
git tag v0.4.0
git push origin main v0.4.0
```

Then on GitHub, [draft a new release](https://github.com/johnclary/johnwave/releases/new):
choose the tag, use it as the title, paste in the notes, attach the zip and publish.

Last, download the zip from the release page and check that it unzips.
