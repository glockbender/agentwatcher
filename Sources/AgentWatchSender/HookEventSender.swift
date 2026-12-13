import AgentWatchCore
import Darwin
import Foundation

/// Writes one message to the local Agent Watch socket before a deadline. The hook sender
/// itself is the Rust one in `native/sender`; this is what the app uses to wake the copy
/// that already runs.
public enum HookEventSender {
    fileprivate static func send(_ message: Data, to socketPath: String, deadline: UInt64) throws {
        let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        guard descriptor >= 0 else {
            throw HookEventSenderError.socketCreationFailed
        }
        defer { close(descriptor) }

        let originalFlags = fcntl(descriptor, F_GETFL)
        guard originalFlags >= 0, fcntl(descriptor, F_SETFL, originalFlags | O_NONBLOCK) == 0 else {
            throw HookEventSenderError.socketConfigurationFailed
        }
        var suppressSIGPIPE: Int32 = 1
        guard
            setsockopt(
                descriptor,
                SOL_SOCKET,
                SO_NOSIGPIPE,
                &suppressSIGPIPE,
                socklen_t(MemoryLayout<Int32>.size)
            ) == 0
        else {
            throw HookEventSenderError.socketConfigurationFailed
        }

        guard var address = PosixSocket.makeAddress(path: socketPath) else {
            throw HookEventSenderError.invalidSocketPath
        }
        try PosixSocket.withSockaddr(&address) { address, length in
            let result = connect(descriptor, address, length)
            if result == 0 || errno == EISCONN {
                return
            }
            guard errno == EINPROGRESS else {
                throw HookEventSenderError.connectionFailed
            }
            try waitForWrite(descriptor, deadline: deadline)

            var socketError: Int32 = 0
            var socketErrorLength = socklen_t(MemoryLayout<Int32>.size)
            guard getsockopt(descriptor, SOL_SOCKET, SO_ERROR, &socketError, &socketErrorLength) == 0,
                socketError == 0
            else {
                throw HookEventSenderError.connectionFailed
            }
        }

        try message.withUnsafeBytes { buffer in
            guard let baseAddress = buffer.baseAddress else {
                throw HookEventSenderError.writeFailed
            }

            var pointer = baseAddress.assumingMemoryBound(to: UInt8.self)
            var remaining = buffer.count
            while remaining > 0 {
                guard DispatchTime.now().uptimeNanoseconds < deadline else {
                    throw HookEventSenderError.timedOut
                }
                let written = write(descriptor, pointer, remaining)
                if written > 0 {
                    pointer = pointer.advanced(by: written)
                    remaining -= written
                    continue
                }
                guard written < 0, errno == EAGAIN || errno == EWOULDBLOCK else {
                    throw HookEventSenderError.writeFailed
                }
                try waitForWrite(descriptor, deadline: deadline)
            }
        }
        _ = shutdown(descriptor, SHUT_WR)
    }

    private static func waitForWrite(_ descriptor: Int32, deadline: UInt64) throws {
        guard
            let revents = PosixSocket.waitForEvents(Int16(POLLOUT), on: descriptor, until: deadline),
            revents & Int16(POLLOUT) != 0
        else {
            throw HookEventSenderError.timedOut
        }
    }
}

/// Sends a bounded local request to reveal the primary Agent Watch widget.
/// Unlike hook delivery, this retries briefly because a second Xcode launch can
/// arrive while the first instance is still creating its socket.
public enum LocalControlSender {
    public static let startupRetryMilliseconds: Int32 = 500
    private static let retryIntervalMicroseconds: useconds_t = 25_000

    @discardableResult
    public static func requestRevealExistingInstance(
        to socketPath: String,
        onFirstFailure: (() -> Void)? = nil
    ) -> Bool {
        let request = LocalAgentWatchControl.revealExistingInstanceRequest()
        guard var message = try? JSONEncoder().encode(request) else {
            return false
        }
        message.append(0x0A)

        let deadline =
            DispatchTime.now().uptimeNanoseconds
            + UInt64(startupRetryMilliseconds) * 1_000_000
        var observedFailure = false
        repeat {
            if (try? HookEventSender.send(message, to: socketPath, deadline: deadline)) != nil {
                return true
            }
            if !observedFailure {
                observedFailure = true
                onFirstFailure?()
            }
            usleep(retryIntervalMicroseconds)
        } while DispatchTime.now().uptimeNanoseconds < deadline

        return false
    }
}

public enum HookEventSenderError: Error, Equatable, Sendable {
    case connectionFailed
    case invalidSocketPath
    case socketConfigurationFailed
    case socketCreationFailed
    case timedOut
    case writeFailed
}
