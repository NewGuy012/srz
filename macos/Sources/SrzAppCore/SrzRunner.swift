import Darwin
import Foundation

private final class ProcessRegistry: @unchecked Sendable {
    private let lock = NSLock()
    private var processes: [ObjectIdentifier: Process] = [:]

    func insert(_ process: Process) {
        lock.withLock {
            processes[ObjectIdentifier(process)] = process
        }
    }

    func remove(_ process: Process) {
        _ = lock.withLock {
            processes.removeValue(forKey: ObjectIdentifier(process))
        }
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
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1.5) {
            if process.isRunning {
                kill(pid, SIGKILL)
            }
        }
    }
}

private final class StreamBuffer: @unchecked Sendable {
    private static let maxStderrBytes = 64 * 1024
    private let lock = NSLock()
    private var stdoutPending = Data()
    private var stderrData = Data()
    private var cancelled = false

    func markCancelled() {
        lock.withLock { cancelled = true }
    }

    var isCancelled: Bool {
        lock.withLock { cancelled }
    }

    func appendStdoutAndTakeLines(_ chunk: Data) -> [Data] {
        guard !chunk.isEmpty else { return [] }
        return lock.withLock {
            stdoutPending.append(chunk)
            var lines: [Data] = []
            while let nlIndex = stdoutPending.firstIndex(of: 0x0A) {
                lines.append(Data(stdoutPending[stdoutPending.startIndex..<nlIndex]))
                let next = stdoutPending.index(after: nlIndex)
                stdoutPending.removeSubrange(stdoutPending.startIndex..<next)
            }
            return lines
        }
    }

    func takeRemainingStdout() -> Data {
        lock.withLock {
            let rest = stdoutPending
            stdoutPending.removeAll()
            return rest
        }
    }

    func appendStderr(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        lock.withLock {
            let remaining = Self.maxStderrBytes - stderrData.count
            guard remaining > 0 else { return }
            stderrData.append(chunk.prefix(remaining))
        }
    }

    func stderrString() -> String {
        lock.withLock {
            String(decoding: stderrData, as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }
}

private final class OutputAccumulator: @unchecked Sendable {
    private static let maxStdoutBytes = 32 * 1024 * 1024
    private static let maxStderrBytes = 64 * 1024
    private let lock = NSLock()
    private var stdout = Data()
    private var stderr = Data()
    private var stdoutOverflowed = false
    private var cancelled = false

    func markCancelled() {
        lock.withLock { cancelled = true }
    }

    func appendStdout(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        lock.withLock {
            let remaining = Self.maxStdoutBytes - stdout.count
            guard remaining > 0 else {
                stdoutOverflowed = true
                return
            }
            if chunk.count > remaining { stdoutOverflowed = true }
            stdout.append(chunk.prefix(remaining))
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

    func snapshot() -> (stdout: Data, stderr: String, overflowed: Bool, cancelled: Bool) {
        lock.withLock {
            (
                stdout,
                String(decoding: stderr, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines),
                stdoutOverflowed,
                cancelled
            )
        }
    }
}

public final class SrzRunner: Sendable {
    private let registry = ProcessRegistry()

    public init() {}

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
        let registry = self.registry
        let box = Process()
        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        let acc = OutputAccumulator()

        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                box.executableURL = binary.url
                box.arguments = args
                box.environment = Self.subprocessEnvironment()
                box.standardOutput = stdoutPipe
                box.standardError = stderrPipe
                let stdinPipe = Self.configureStdin(for: box, data: stdin)

                stdoutPipe.fileHandleForReading.readabilityHandler = { handle in
                    let chunk = handle.availableData
                    if chunk.isEmpty {
                        handle.readabilityHandler = nil
                    } else {
                        acc.appendStdout(chunk)
                    }
                }
                stderrPipe.fileHandleForReading.readabilityHandler = { handle in
                    let chunk = handle.availableData
                    if chunk.isEmpty {
                        handle.readabilityHandler = nil
                    } else {
                        acc.appendStderr(chunk)
                    }
                }

                box.terminationHandler = { proc in
                    stdoutPipe.fileHandleForReading.readabilityHandler = nil
                    stderrPipe.fileHandleForReading.readabilityHandler = nil
                    acc.appendStdout(stdoutPipe.fileHandleForReading.readDataToEndOfFile())
                    acc.appendStderr(stderrPipe.fileHandleForReading.readDataToEndOfFile())
                    registry.remove(proc)

                    let (outData, errText, overflowed, cancelled) = acc.snapshot()
                    if cancelled {
                        continuation.resume(throwing: CancellationError())
                    } else if overflowed {
                        continuation.resume(throwing: SrzError.decodingFailed("Command output exceeded 32 MB safety limit"))
                    } else if proc.terminationStatus == 0 {
                        continuation.resume(returning: outData)
                    } else {
                        continuation.resume(throwing: SrzError.commandFailed(
                            status: proc.terminationStatus,
                            message: errText
                        ))
                    }
                }

                registry.insert(box)
                do {
                    try box.run()
                    if let stdinPipe, let stdin {
                        Self.writeStdinAsync(pipe: stdinPipe, data: stdin)
                    }
                } catch {
                    stdoutPipe.fileHandleForReading.readabilityHandler = nil
                    stderrPipe.fileHandleForReading.readabilityHandler = nil
                    registry.remove(box)
                    continuation.resume(throwing: error)
                }
            }
        } onCancel: {
            acc.markCancelled()
            ProcessRegistry.terminateGracefully(box)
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
            let stdoutPipe = Pipe()
            let stderrPipe = Pipe()
            let buffer = StreamBuffer()
            let registry = self.registry

            process.executableURL = binary.url
            process.arguments = args
            process.environment = Self.subprocessEnvironment()
            process.standardOutput = stdoutPipe
            process.standardError = stderrPipe
            let stdinPipe = Self.configureStdin(for: process, data: stdin)

            stdoutPipe.fileHandleForReading.readabilityHandler = { handle in
                let chunk = handle.availableData
                if chunk.isEmpty {
                    handle.readabilityHandler = nil
                    return
                }
                let decoder = StreamEventDecoder.makeDecoder()
                for line in buffer.appendStdoutAndTakeLines(chunk) {
                    if let event = try? StreamEventDecoder.decode(line: line, as: resultType, decoder: decoder) {
                        continuation.yield(event)
                    }
                }
            }

            stderrPipe.fileHandleForReading.readabilityHandler = { handle in
                let chunk = handle.availableData
                if chunk.isEmpty {
                    handle.readabilityHandler = nil
                    return
                }
                buffer.appendStderr(chunk)
            }

            process.terminationHandler = { proc in
                stdoutPipe.fileHandleForReading.readabilityHandler = nil
                stderrPipe.fileHandleForReading.readabilityHandler = nil

                let decoder = StreamEventDecoder.makeDecoder()
                let tail = stdoutPipe.fileHandleForReading.readDataToEndOfFile()
                for line in buffer.appendStdoutAndTakeLines(tail) {
                    if let event = try? StreamEventDecoder.decode(line: line, as: resultType, decoder: decoder) {
                        continuation.yield(event)
                    }
                }
                let finalLine = buffer.takeRemainingStdout()
                if !finalLine.isEmpty,
                   let event = try? StreamEventDecoder.decode(line: finalLine, as: resultType, decoder: decoder)
                {
                    continuation.yield(event)
                }

                buffer.appendStderr(stderrPipe.fileHandleForReading.readDataToEndOfFile())
                registry.remove(proc)

                if buffer.isCancelled {
                    continuation.finish(throwing: CancellationError())
                } else if proc.terminationStatus == 0 {
                    continuation.finish()
                } else {
                    continuation.finish(throwing: SrzError.commandFailed(
                        status: proc.terminationStatus,
                        message: buffer.stderrString()
                    ))
                }
            }

            continuation.onTermination = { termination in
                if case .cancelled = termination {
                    buffer.markCancelled()
                    ProcessRegistry.terminateGracefully(process)
                }
            }

            registry.insert(process)
            if buffer.isCancelled {
                stdoutPipe.fileHandleForReading.readabilityHandler = nil
                stderrPipe.fileHandleForReading.readabilityHandler = nil
                registry.remove(process)
                continuation.finish(throwing: CancellationError())
                return
            }
            do {
                try process.run()
                if let stdinPipe, let stdin {
                    Self.writeStdinAsync(pipe: stdinPipe, data: stdin)
                }
            } catch {
                stdoutPipe.fileHandleForReading.readabilityHandler = nil
                stderrPipe.fileHandleForReading.readabilityHandler = nil
                registry.remove(process)
                continuation.finish(throwing: error)
            }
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
