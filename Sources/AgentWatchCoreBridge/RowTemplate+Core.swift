import AgentWatchCore
import Foundation

/// The rules of the row's template, kept by the Rust core (`native/core/src/widget_row.rs`):
/// how a template is repaired, how it is read from the settings file and written back, and
/// which parts give way when the widget narrows. A template crosses as its spelling, the words
/// the settings file uses; the app keeps its own typed value.
///
/// A question about somebody's template answers `nil` when the core refuses it, and the debug
/// build stops; the standard template and the parts that give way are always there (ADR-0071).
public enum RowTemplateCore {
    /// A template field by field, its kinds of work in the order the row counts them.
    public struct Spelling: Codable, Equatable, Sendable {
        public var parts: [String]
        public var flexible: String?
        public var counterKinds: [String]
        public var nameStyle: String
        public var modelStyle: String
        public var contextStyle: String
        public var resourceStyle: String
        public var reservesDismissColumn: Bool

        public init(
            parts: [String], flexible: String?, counterKinds: [String], nameStyle: String, modelStyle: String,
            contextStyle: String, resourceStyle: String, reservesDismissColumn: Bool
        ) {
            self.parts = parts
            self.flexible = flexible
            self.counterKinds = counterKinds
            self.nameStyle = nameStyle
            self.modelStyle = modelStyle
            self.contextStyle = contextStyle
            self.resourceStyle = resourceStyle
            self.reservesDismissColumn = reservesDismissColumn
        }

        private enum CodingKeys: String, CodingKey {
            case parts, flexible, counterKinds, nameStyle, modelStyle, contextStyle, resourceStyle
            case reservesDismissColumn
        }

        /// `flexible` is written even when there is none, as `null`: the core reads a missing
        /// field and a `null` alike, and one shape is easier to read in a log.
        public func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(parts, forKey: .parts)
            try container.encode(flexible, forKey: .flexible)
            try container.encode(counterKinds, forKey: .counterKinds)
            try container.encode(nameStyle, forKey: .nameStyle)
            try container.encode(modelStyle, forKey: .modelStyle)
            try container.encode(contextStyle, forKey: .contextStyle)
            try container.encode(resourceStyle, forKey: .resourceStyle)
            try container.encode(reservesDismissColumn, forKey: .reservesDismissColumn)
        }
    }

    /// The template these fields make, as the repairs leave it: one gap, each part once, a part
    /// that gives way when one can, every kind counted when none was chosen.
    public static func repaired(_ template: Spelling) -> Spelling? {
        RustCore.ask(Template(op: "rowLayout", template: template), answering: Spelling.self)
    }

    /// The template the settings file's values hold. Never refused: what cannot be read is the
    /// standard template.
    public static func read(settings: [String: JSONValue]) -> Spelling? {
        RustCore.ask(Read(settings: settings), answering: Spelling.self)
    }

    /// The template a fresh install gets: what a file with no template reads as.
    public static func standard() -> Spelling {
        RustCore.require(Read(settings: [:]), answering: Spelling.self)
    }

    /// Every key of the template as the settings file keeps it.
    public static func values(of template: Spelling) -> [String: JSONValue]? {
        RustCore.ask(Template(op: "rowLayoutValues", template: template), answering: [String: JSONValue].self)
    }

    /// The parts that narrow when the widget does.
    public static func partsGivingWay() -> [String] {
        RustCore.require(GivingWay(), answering: [String].self)
    }

    private struct Template: Encodable {
        let op: String
        let template: Spelling
    }

    private struct Read: Encodable {
        let op = "rowLayoutRead"
        let settings: [String: JSONValue]
    }

    private struct GivingWay: Encodable {
        let op = "rowPartsGivingWay"
    }
}
