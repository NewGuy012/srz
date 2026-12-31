import Darwin
import Foundation

private final class ProcessRegistry: @unchecked Sendable {
    private let lock = NSLock()
    private var processes: [ObjectIdentifier: Process] = [:]

    func insert(_ process: Process) {
        lock.withLock { processes[ObjectIdentifier(process)] = process }
    }

    func remove(_ process: Process) {
        _ = lock.withLock { processes.removeValue(forKey: ObjectIdentifier(process)) }
    }

    func terminateAll() {
        let active: [Process] = lock.withLock {
            let list = Array(processes.values)
            processes.removeAll()
            return list
        }
        for process in active where process.isRunning {
            Self.terminateGracefully(process)
        }
    }

    static func terminateGracefully(_ process: Process) {
        guard process.isRunning else { return }
        let pid = process.processIdentifier
        process.terminate()
        // Guard pid > 0 so SIGKILL can never target the process group (0) or all user processes (-1).
        guard pid > 0 else { return }
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1.5) {
            if process.isRunning {
                kill(pid, SIGKILL)
            }
        }
    }
}

private final class SubprocessState: @unchecked Sendable {
    private static let maxStderrBytes = 64 * 1024
    private let lock = NSLock()
    private var stderr = Data()
    private var cancelled = false
    private var launched = false
    private var stdoutClosed = false
    private var stderrClosed = false

    func requestCancel() -> Bool {
        lock.withLock {
            cancelled = true
            return launched
        }
    }

    var isCancelled: Bool {
        lock.withLock { cancelled }
    }

    func markLaunched() -> Bool {
        lock.withLock {
            launched = true
            return cancelled
        }
    }

    func markStdoutClosed() -> Bool {
        lock.withLock {
            guard !stdoutClosed else { return false }
            stdoutClosed = true
            return true
        }
    }

    func markStderrClosed() -> Bool {
        lock.withLock {
            guard !stderrClosed else { return false }
            stderrClosed = true
            return true
        }
    }

    func appendStderr(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        lock.withLock {
            let remaining = Self.maxStderrBytes - stderr.count
            guard remaining > 0 else { return }
            stderr.append(chunk.prefix(remaining))
        }
    }

    func stderrString() -> String {
        lock.withLock {
            String(decoding: stderr, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }
}

private final class BufferedStdout: @unchecked Sendable {
    private static let maxBytes = 32 * 1024 * 1024
    private let lock = NSLock()
    private var data = Data()
    private var overflowed = false

    func append(_ chunk: Data) -> Bool {
        guard !chunk.isEmpty else { return false }
        return lock.withLock {
            let remaining = Self.maxBytes - data.count
            guard remaining > 0 else {
                overflowed = true
                return true
            }
            if chunk.count > remaining { overflowed = true }
            data.append(chunk.prefix(remaining))
            return overflowed
        }
    }

    func snapshot() -> (data: Data, overflowed: Bool) {
        lock.withLock { (data, overflowed) }
    }
}

private final class StreamLineBuffer<ResultValue: Decodable & Sendable>: @unchecked Sendable {
    private let maxLineBytes: Int
    private let lock = NSLock()
    private let decoder = StreamEventDecoder.makeDecoder()
    private var pending = Data()
    private var overflowed = false

    init(maxLineBytes: Int) {
        self.maxLineBytes = maxLineBytes
    }

    var didOverflow: Bool {
        lock.withLock { overflowed }
    }

    func append(_ chunk: Data) -> (events: [StreamEvent<ResultValue>], overflowed: Bool) {
        guard !chunk.isEmpty else { return ([], false) }
        return lock.withLock {
            guard !overflowed else { return ([], true) }
            var events: [StreamEvent<ResultValue>] = []
            var cursor = chunk.startIndex

            while let nl = chunk[cursor...].firstIndex(of: 0x0A) {
                let slice = chunk[cursor..<nl]
                if pending.count + slice.count > maxLineBytes {
                    overflowed = true
                    pending.removeAll()
                    return (events, true)
                }
                let line: Data
                if pending.isEmpty {
                    line = Data(slice)
                } else {
                    pending.append(slice)
                    line = pending
                    pending = Data()
                }
                if let event = try? StreamEventDecoder.decode(line: line, as: ResultValue.self, decoder: decoder) {
                    events.append(event)
                }
                cursor = chunk.index(after: nl)
            }

            let tail = chunk[cursor...]
            if !tail.isEmpty {
                if pending.count + tail.count > maxLineBytes {
                    overflowed = true
                    pending.removeAll()
                    return (events, true)
                }
                pending.append(tail)
            }
            return (events, false)
        }
    }

    func flushTail() -> StreamEvent<ResultValue>? {
        lock.withLock {
            guard !overflowed, !pending.isEmpty else { return nil }
            let line = pending
            pending.removeAll()
            return try? StreamEventDecoder.decode(line: line, as: ResultValue.self, decoder: decoder)
        }
    }
}

public final class SrzRunner: Sendable {
    static let defaultMaxStreamLineBytes = 4 * 1024 * 1024

    private let registry = ProcessRegistry()
    private let maxStreamLineBytes: Int

    public init() {
        self.maxStreamLineBytes = Self.defaultMaxStreamLineBytes
    }

    init(maxStreamLineBytes: Int) {
        self.maxStreamLineBytes = maxStreamLineBytes
    }

    public func terminateAll() {
        registry.terminateAll()
    }

    public func resolveBinary(customPath: String?) throws -> BinaryLocator.Resolution {
        guard let resolved = BinaryLocator.resolve(customPath: customPath) else {
            throw SrzError.binaryNotFound(customPath: InputClassifier.trimmedNonEmpty(customPath))
        }
        return resolved
    }

    public func runRaw(
        args: [String],
        stdin: Data? = nil,
        customBinaryPath: String? = nil
    ) async throws -> Data {
        let binary = try resolveBinary(customPath: customBinaryPath)
        let process = Process()
        let state = SubprocessState()
        let stdout = BufferedStdout()

        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                launch(
                    process: process,
                    state: state,
                    binaryURL: binary.url,
                    args: args,
                    stdin: stdin,
                    onStdout: { chunk in
                        if stdout.append(chunk) {
                            ProcessRegistry.terminateGracefully(process)
                        }
                    },
                    onFinish: { status, stderr, cancelled in
                        let (outData, overflowed) = stdout.snapshot()
                        if cancelled {
                            continuation.resume(throwing: CancellationError())
                        } else if overflowed {
                            continuation.resume(throwing: SrzError.decodingFailed("Command output exceeded 32 MB safety limit"))
                        } else if status == 0 {
                            continuation.resume(returning: outData)
                        } else {
                            continuation.resume(throwing: SrzError.commandFailed(status: status, message: stderr))
                        }
                    },
                    onLaunchError: { error in
                        continuation.resume(throwing: error)
                    }
                )
            }
        } onCancel: {
            if state.requestCancel() {
                ProcessRegistry.terminateGracefully(process)
            }
        }
    }

    public func runJSON<T: Decodable & Sendable>(
        _ type: T.Type,
        args: [String],
        stdin: Data? = nil,
        customBinaryPath: String? = nil
    ) async throws -> T {
        let data = try await runRaw(args: args, stdin: stdin, customBinaryPath: customBinaryPath)
        do {
            return try StreamEventDecoder.makeDecoder().decode(T.self, from: data)
        } catch {
            let preview = String(decoding: data.prefix(240), as: UTF8.self)
            throw SrzError.decodingFailed("\(error.localizedDescription) — \(preview)")
        }
    }

    public func runVoid(args: [String], customBinaryPath: String? = nil) async throws {
        _ = try await runRaw(args: args, customBinaryPath: customBinaryPath)
    }

    public func version(customBinaryPath: String? = nil) async throws -> String {
        let data = try await runRaw(args: ["--version"], customBinaryPath: customBinaryPath)
        return String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public func streamEvents<ResultValue: Decodable & Sendable>(
        args: [String],
        stdin: Data? = nil,
        resultType: ResultValue.Type,
        customBinaryPath: String? = nil
    ) -> AsyncThrowingStream<StreamEvent<ResultValue>, Error> {
        AsyncThrowingStream { continuation in
            let binary: BinaryLocator.Resolution
            do {
                binary = try resolveBinary(customPath: customBinaryPath)
            } catch {
                continuation.finish(throwing: error)
                return
            }

            let process = Process()
            let state = SubprocessState()
            let lineBuffer = StreamLineBuffer<ResultValue>(maxLineBytes: maxStreamLineBytes)

            continuation.onTermination = { termination in
                if case .cancelled = termination, state.requestCancel() {
                    ProcessRegistry.terminateGracefully(process)
                }
            }

            launch(
                process: process,
                state: state,
                binaryURL: binary.url,
                args: args,
                stdin: stdin,
                onStdout: { chunk in
                    let (events, overflowed) = lineBuffer.append(chunk)
                    for event in events {
                        continuation.yield(event)
                    }
                    if overflowed {
                        ProcessRegistry.terminateGracefully(process)
                    }
                },
                onFinish: { status, stderr, cancelled in
                    if !cancelled && !lineBuffer.didOverflow, let tail = lineBuffer.flushTail() {
                        continuation.yield(tail)
                    }
                    if cancelled {
                        continuation.finish(throwing: CancellationError())
                    } else if lineBuffer.didOverflow {
                        continuation.finish(throwing: SrzError.decodingFailed("Stream line exceeded safety limit"))
                    } else if status == 0 {
                        continuation.finish()
                    } else {
                        continuation.finish(throwing: SrzError.commandFailed(status: status, message: stderr))
                    }
                },
                onLaunchError: { error in
                    continuation.finish(throwing: error)
                }
            )
        }
    }

    private func launch(
        process: Process,
        state: SubprocessState,
        binaryURL: URL,
        args: [String],
        stdin: Data?,
        onStdout: @escaping @Sendable (Data) -> Void,
        onFinish: @escaping @Sendable (Int32, String, Bool) -> Void,
        onLaunchError: @escaping @Sendable (Error) -> Void
    ) {
        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        let readGroup = DispatchGroup()
        let registry = self.registry

        process.executableURL = binaryURL
        process.arguments = args
        process.environment = Self.subprocessEnvironment()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe
        let stdinPipe = Self.configureStdin(for: process, data: stdin)

        func abortBeforeLaunch(_ error: Error) {
            stdoutPipe.fileHandleForReading.readabilityHandler = nil
            stderrPipe.fileHandleForReading.readabilityHandler = nil
            if state.markStdoutClosed() { readGroup.leave() }
            if state.markStderrClosed() { readGroup.leave() }
            try? stdoutPipe.fileHandleForWriting.close()
            try? stderrPipe.fileHandleForWriting.close()
            try? stdinPipe?.fileHandleForReading.close()
            try? stdinPipe?.fileHandleForWriting.close()
            registry.remove(process)
            onLaunchError(error)
        }

        // Synchronize EOF on both pipes before completion so terminationHandler never races readabilityHandler.
        readGroup.enter()
        readGroup.enter()

        stdoutPipe.fileHandleForReading.readabilityHandler = { handle in
            let chunk = handle.availableData
            if chunk.isEmpty {
                handle.readabilityHandler = nil
                if state.markStdoutClosed() { readGroup.leave() }
                return
            }
            onStdout(chunk)
        }

        stderrPipe.fileHandleForReading.readabilityHandler = { handle in
            let chunk = handle.availableData
            if chunk.isEmpty {
                handle.readabilityHandler = nil
                if state.markStderrClosed() { readGroup.leave() }
                return
            }
            state.appendStderr(chunk)
        }

        process.terminationHandler = { proc in
            registry.remove(proc)
            let status = proc.terminationStatus
            readGroup.notify(queue: .global(qos: .userInitiated)) {
                onFinish(status, state.stderrString(), state.isCancelled)
            }
        }

        registry.insert(process)
        if state.isCancelled {
            abortBeforeLaunch(CancellationError())
            return
        }

        do {
            try process.run()
        } catch {
            abortBeforeLaunch(error)
            return
        }

        // Close parent copies of child-side FDs so child exit delivers kernel EOF immediately.
        try? stdoutPipe.fileHandleForWriting.close()
        try? stderrPipe.fileHandleForWriting.close()
        try? stdinPipe?.fileHandleForReading.close()

        if state.markLaunched() {
            ProcessRegistry.terminateGracefully(process)
        }

        if let stdinPipe, let stdin {
            Self.writeStdinAsync(pipe: stdinPipe, data: stdin)
        }
    }

    private static func subprocessEnvironment() -> [String: String] {
        var env = ProcessInfo.processInfo.environment
        env["NO_COLOR"] = "1"
        return env
    }

    private static func configureStdin(for process: Process, data: Data?) -> Pipe? {
        guard data != nil else {
            process.standardInput = FileHandle.nullDevice
            return nil
        }
        let pipe = Pipe()
        process.standardInput = pipe
        return pipe
    }

    private static func writeStdinAsync(pipe: Pipe, data: Data) {
        DispatchQueue.global(qos: .userInitiated).async {
            let handle = pipe.fileHandleForWriting
            defer { try? handle.close() }
            try? handle.write(contentsOf: data)
        }
    }
}
