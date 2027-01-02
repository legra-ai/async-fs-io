# async-fs-io

[![Crates.io](https://img.shields.io/crates/v/async-fs-io.svg)](https://crates.io/crates/async-fs-io)
[![Documentation](https://docs.rs/async-fs-io/badge.svg)](https://docs.rs/async-fs-io)
[![CI](https://github.com/legra-ai/async-fs-io/actions/workflows/ci.yml/badge.svg)](https://github.com/legra-ai/async-fs-io/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-APACHE)

Async-first filesystem primitives for Tokio applications that must keep file
I/O centralized, bounded, and observable.

The crate provides:

- `AsyncFile`, an async low-level file handle for sequential and random-access
  operations;
- bounded whole-file reads that require an explicit byte ceiling;
- streaming directory traversal with one directory entry in flight;
- atomic writes that stream through a temporary file;
- asynchronous temporary-directory cleanup with awaited removal and drop guards;
- typed filesystem errors retaining OS error kinds, codes, paths and sources;
- explicit open options, exclusive directory creation, and async seek support;
- `AsyncFile::open_regular`, which opens a path only if its last component is a
  regular file, without following a symbolic link there and without waiting on a
  FIFO.

Large files and directories are never implicitly loaded into memory. Use
`AsyncFile` or the streaming helpers for unbounded data and use bounded reads
only when the caller has an explicit size contract.

## Enforcing the filesystem boundary

The crate is designed to be the single filesystem boundary for an application.
Do not call `std::fs`, `tokio::fs`, blocking filesystem APIs, or private wrappers
around them anywhere else in the repository.

Run the repository lint with:

```text
./.scripts/lint-fs-io.sh --allow-path src
```

Copy that command into CI and the repository's pre-commit hook (this
repository runs it in both). In a consuming repository, omit
`--allow-path src`; the consumer has no filesystem backend allowlist. The
lint scans production code, tests, benchmarks, and private helpers, and it
matches both fully-qualified paths (`std::fs::read`) **and** the import
statements themselves (`use std::fs;`, `use tokio::fs as t;`), so aliasing
cannot slip a call past it. Its only allowlist in this repository is the
audited backend implementation under `src`.

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE));
- MIT License ([LICENSE-MIT](LICENSE-MIT)).


## Developer hooks and dependency ownership

Enable the repository's existing hooks explicitly from its root:

```sh
git config --local core.hooksPath .githooks
```

Filesystem primitives cannot depend on Rhusky: Rhusky itself uses this
crate. Build-time installation would introduce a dependency loop and
could change a consumer's Git configuration through inherited settings.
This crate has no build script or hook-installer dependency. A shipped
integration test builds it as a dependency with an inherited repository
root and verifies that the consumer's hooks stay unchanged.

The shared CI pipeline validates packaged tests on Linux, macOS and
Windows, then publishes only the exact tested revision. See
`.github/PUBLISH.md` for the single release path.

## Anonymous spools

Use `AsyncFile::anonymous(directory).await` for downloads and parser spools
that need streaming reads, writes, and rewinding. Creation runs on a blocking
worker through `tempfile`'s platform-specific anonymous-file primitive. The OS
removes the file when its final handle closes, including when a consumer task
is cancelled. This avoids relying on an async cleanup future to run after
cancellation.

An anonymous handle has no application pathname: `AsyncFile::path()` returns
`None`. Named handles return `Some(path)`. Errors retain the anonymous file's
creation directory and original I/O source, rather than inventing a filename.
OS error-code classification also traverses nested I/O error context.

## Handling filesystem errors

`FsError::Io` retains the original `std::io::Error`, the operation, and the
path as a `PathBuf`. Use `error.kind()` for portable classification and
`error.raw_os_error()` only for platform-specific handling. Both return `None`
for errors without an OS source; do not parse display strings. If cleanup also
fails, `FsError::Cleanup` retains both errors and classification follows the
primary failure.

`OpenOptions` supports explicit read/write, append, truncate and exclusive
creation flags. `create_dir` fails if the path already exists, whereas
`ensure_dir` creates missing parents and accepts an existing directory.
`remove_dir` removes only an empty directory and reports missing paths.
`AsyncFile` implements Tokio's `AsyncRead`, `AsyncWrite`, and `AsyncSeek` traits
for streaming adapters without exposing its underlying file descriptor.

`metadata`, `symlink_metadata`, and `AsyncFile::metadata` return the same OS
metadata type, including file kind and permissions. Reading these already
captured attributes does not perform filesystem I/O. `copy` preserves OS copy
semantics, including source permissions, without whole-file buffering.
`remove_dir_all` reports a missing directory as an error; use
`remove_dir_all_if_exists` when idempotent cleanup is explicitly intended.
`FileSystemSpace::of` reads the size and the free room of the filesystem that
holds a path, for callers that must leave room for others.

## Opening only a regular file

`AsyncFile::open_regular(path).await` opens an existing file for reading when
the last component of the path is a regular file. A symbolic link (also a
dangling one), a directory, a FIFO, a socket, a device, and on Windows every
reparse point, junctions included, return `FsError::NotRegularFile { path }`. A
path that doesn't exist returns the usual `FsError::Io` of kind `NotFound`.

The type is read from the opened handle, never from the path: a file that is
replaced between a look at the path and the open never gives a handle to
something else. The call never waits for the writer of a FIFO. Use it for paths
that come from outside, such as entries of a directory that others can write.

On Windows "every reparse point" includes files that look ordinary: a file on
a volume with data deduplication and a cloud-folder file that shows as a reparse
point are refused too. A named pipe is opened at the identification level, so
the server of a pipe on the same computer cannot act with the rights of the
opening process. For a pipe on another computer Windows ignores this level.
Refuse network paths (`\\server\...`) yourself if the path comes from outside.
A file in remote storage is read there and is not moved back to local storage.
On Unix a path
that ends in a slash (`file/`, `link/`) returns `FsError::Io`, not
`FsError::NotRegularFile`; a link is not followed that way either.

Only the last component is protected. Symbolic links in earlier components are
followed as in `AsyncFile::open`; resolving a whole path without any link is
outside this function. Opening a device or a Windows named pipe in order to
refuse it can be seen by its other side. The API documentation of
`AsyncFile::open_regular` names the flags per platform and their sources.

## Release policy

Automated releases increment only the patch number, including features and
breaking changes. Conventional commits still identify breaking changes
accurately, but those markers never trigger a minor or major release on their
own: whether a change warrants a minor or major version is a manual decision
by the maintainer.

### Synchronous native libraries

Use `AsyncFile::with_blocking_io` when a native parser or serializer requires
`std::io::Read`, `Write`, or `Seek`. The callback borrows an SDK-owned
`BlockingFile` in one blocking job. File operations run directly in that job;
they do not enqueue nested Tokio filesystem jobs that could exhaust the pool.
The callback may call `sync_all` before returning. Its borrowed handle cannot
escape. Cancellation does not stop a callback that is already running, and a
callback panic returns `FsError::BlockingTask`.

Use `with_blocking_fs` for synchronous native interfaces that request multiple
files through callbacks (for example a compiler's source and asset resolver).
The callback borrows a `BlockingFs` capability with explicit bounded byte/text
reads. The capability cannot escape into an async task or the returned value;
scoped native parallel work must finish before the callback returns. All reads
execute directly in that single blocking job. This avoids queuing file I/O
behind the native library on the same blocking pool.

For larger inputs, `BlockingFs::open` and `BlockingFs::create_new` return owned
`BlockingFile` handles that stream, for archive extraction and for parsers that
take ownership of their reader. `BlockingFile::try_clone` duplicates a handle
for libraries that open several readers on one file; the duplicates share one
file position. Use these handles only within the native scope and drop them
before it returns.

`FsError` converts to `std::io::Error` for native-library error interfaces,
preserving the I/O kind and keeping filesystem context as the error source.

For indivisible publication commits, the same native scope provides streamed
`read_dir`, metadata and existence checks, directory creation/removal, rename,
byte writes, exclusively created synced ticket files, and non-blocking advisory
leases. Keep ownership validation, promotion, and rollback in one callback so
cancelling its awaiter cannot release the lease halfway through the commit.
Directory streams borrow the scope and cannot escape it. Explicit native lease
release reports unlock failures; `ExclusiveLock::release().await` provides the
same error reporting to ordinary async callers.

## Temporary directory ownership

`TempDir::create(root).await` creates a guard on the current Tokio runtime.
`TempDir::create_private(root, prefix).await` does the same for a directory with
a recognizable name that only the current user can enter (mode `0700` on Unix).
Await `directory.remove().await` to wait for removal and receive its error.
Dropping the guard requests asynchronous cleanup on the creating runtime,
including when the guard is dropped by a native worker or another thread.
Keep that runtime alive until cleanup completes; await removal before runtime
shutdown when completion is required. A cancelled removal future leaves the
cleanup worker running.
