import AgentWatchCore
import Darwin
import Foundation

/// Keeps one Agent Watch running at a time.
///
/// A hook delivers to one socket name, so a second instance would either take that name from
/// the first or listen where no hook looks. Neither is a state worth having, and the second
/// one is invisible: the extra window fills with nothing and says nothing about why.
final class SingleInstanceCoordinator {
    private let directoryURL: URL?
    private var lockDescriptor: Int32?

    init(directoryURL: URL? = nil) {
        self.directoryURL = directoryURL
    }

    deinit {
        releaseLock()
    }

    enum Launch: Equatable {
        /// This process is the one that may run.
        case allowed
        /// Another copy runs. This one is expected to hand its launch over and exit.
        case anotherCopyRuns
        /// The folder or the lock in it cannot be opened, so nobody can tell. Without the folder
        /// there is no socket either, and the app would run without hearing one hook.
        case folderUnavailable
    }

    func launch() -> Launch {
        acquireLock()
    }

    func socketURL() -> URL? {
        preparedDirectoryURL().map { AgentWatchPaths.socketURL(inDirectory: $0) }
    }

    private func acquireLock() -> Launch {
        if lockDescriptor != nil {
            return .allowed
        }

        guard let lockURL = preparedDirectoryURL()?.appendingPathComponent("instance.lock") else {
            return .folderUnavailable
        }
        let descriptor = open(lockURL.path, O_RDWR | O_CREAT, S_IRUSR | S_IWUSR)
        guard descriptor >= 0 else {
            return .folderUnavailable
        }
        guard flock(descriptor, LOCK_EX | LOCK_NB) == 0 else {
            let taken = errno == EWOULDBLOCK
            close(descriptor)
            return taken ? .anotherCopyRuns : .folderUnavailable
        }
        lockDescriptor = descriptor
        return .allowed
    }

    private func releaseLock() {
        guard let lockDescriptor else {
            return
        }

        flock(lockDescriptor, LOCK_UN)
        close(lockDescriptor)
        self.lockDescriptor = nil
    }

    private func preparedDirectoryURL() -> URL? {
        if let directoryURL {
            return directoryURL
        }
        guard let directoryURL = AgentWatchPaths.supportDirectory() else {
            return nil
        }
        do {
            try FileManager.default.createDirectory(
                at: directoryURL,
                withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
        } catch {
            return nil
        }
        return directoryURL
    }
}
