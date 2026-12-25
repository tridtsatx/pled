import XCTest
@testable import PledRC

final class DeepLinkAndParserTests: XCTestCase {
    // MARK: - Helpers

    private func makePairingCode(
        hostKeyByte: UInt8 = 0xAB,
        secretByte: UInt8 = 0xCD,
        expiresAt: Int64 = 1_900_000_000,
        relayURL: String = "wss://relay.pled.example/ws"
    ) -> String {
        var bytes = [UInt8]()
        bytes.append(contentsOf: repeatElement(hostKeyByte, count: 32))
        bytes.append(contentsOf: repeatElement(secretByte, count: 32))
        var be = expiresAt.bigEndian
        withUnsafeBytes(of: &be) { bytes.append(contentsOf: $0) }
        bytes.append(contentsOf: relayURL.utf8)

        let base64 = Data(bytes)
            .base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        return "pled://pair/1/\(base64)"
    }

    // MARK: - DeepLinkHandler

    func testValidRelayPairingLink() throws {
        let raw = makePairingCode(expiresAt: 1_900_000_000, relayURL: "wss://relay.pled.example/room")
        let confirmation = try DeepLinkHandler.parse(raw)

        XCTAssertEqual(confirmation.relayURL, "wss://relay.pled.example/room")
        XCTAssertFalse(confirmation.isLoopback)
        XCTAssertEqual(confirmation.hostKeyHex, String(repeating: "ab", count: 32))
        XCTAssertTrue(confirmation.hostFingerprint.hasPrefix("ABAB ABAB"))
        XCTAssertEqual(confirmation.expiresAt, Date(timeIntervalSince1970: 1_900_000_000))
        XCTAssertFalse(confirmation.isExpired(at: Date(timeIntervalSince1970: 1_899_999_999)))
        XCTAssertTrue(confirmation.isExpired(at: Date(timeIntervalSince1970: 1_900_000_000)))
        XCTAssertFalse(confirmation.debugDescription.contains(confirmation.rawCode))
        XCTAssertFalse(confirmation.description.contains(confirmation.rawCode))
    }

    func testCaseInsensitiveSchemeAndStripsQueryFragment() throws {
        let raw = makePairingCode(relayURL: "wss://relay.pled.example")
        let suffix = raw.dropFirst("pled://pair/1/".count)
        let decorated = "PLED://PAIR/1/\(suffix)/?utm=test#frag"
        let confirmation = try DeepLinkHandler.parse(decorated)

        XCTAssertEqual(confirmation.rawCode, raw)
        XCTAssertEqual(confirmation.relayURL, "wss://relay.pled.example")
    }

    func testValidLoopbackTCPAndWSLinks() throws {
        let tcpCode = makePairingCode(relayURL: "tcp://127.0.0.1:44123")
        let tcp = try DeepLinkHandler.parse(tcpCode)
        XCTAssertTrue(tcp.isLoopback)
        XCTAssertEqual(tcp.relayURL, "tcp://127.0.0.1:44123")

        let wsIPv6Code = makePairingCode(relayURL: "ws://[::1]:8080/ws")
        let ws = try DeepLinkHandler.parse(wsIPv6Code)
        XCTAssertTrue(ws.isLoopback)
        XCTAssertEqual(ws.relayURL, "ws://[::1]:8080/ws")
    }

    func testRejectsInvalidPairingLinksWithoutLeakingSecrets() {
        let badCases: [(String, DeepLinkError)] = [
            ("https://example.com/pair", .notPledScheme),
            ("pled://docs/start", .unsupportedKind("docs")),
            ("pled://pair/2/AAAA", .malformedPairingCode),
            ("pled://pair/1/", .malformedPairingCode),
            ("pled://pair/1/not+base64/url=", .malformedPairingCode),
            ("pled://pair/1/AAAA", .malformedPairingCode),
            (makePairingCode(relayURL: "ws://example.com/ws"), .unsupportedRemoteURL),
            (makePairingCode(relayURL: "tcp://192.168.1.5:8080"), .unsupportedRemoteURL),
            (makePairingCode(relayURL: "tcp://127.0.0.1:8080/path"), .unsupportedRemoteURL),
            (makePairingCode(relayURL: "wss://user:pass@relay.example"), .unsupportedRemoteURL),
            (makePairingCode(relayURL: "wss://relay.example?token=1"), .unsupportedRemoteURL),
        ]

        for (input, expected) in badCases {
            XCTAssertThrowsError(try DeepLinkHandler.parse(input), "Expected error for \(input)") { error in
                XCTAssertEqual(error as? DeepLinkError, expected)
                if input.hasPrefix("pled://pair/1/") {
                    let body = String(input.dropFirst("pled://pair/1/".count))
                    if !body.isEmpty {
                        XCTAssertFalse(error.localizedDescription.contains(body))
                    }
                }
            }
        }
    }

    // MARK: - MarkdownParser

    func testParsesBlocksAndInlineFormatting() {
        let sample = """
        # Title

        Paragraph with **bold**, *italic*, ~~old~~, and `code`.

        - first
        - second

        3. third
        4. fourth

        > Quoted line

        ---

        ```swift
        let x = 1
        ```
        """

        let blocks = MarkdownParser.parse(sample)
        XCTAssertEqual(blocks.count, 7)

        XCTAssertEqual(blocks[0], .heading(level: 1, spans: [.text("Title")]))
        XCTAssertEqual(blocks[1], .paragraph(spans: [
            .text("Paragraph with "),
            .strong([.text("bold")]),
            .text(", "),
            .emphasis([.text("italic")]),
            .text(", "),
            .strikethrough([.text("old")]),
            .text(", and "),
            .code("code"),
            .text("."),
        ]))
        XCTAssertEqual(blocks[2], .bulletList(items: [[.text("first")], [.text("second")]]))
        XCTAssertEqual(blocks[3], .orderedList(start: 3, items: [[.text("third")], [.text("fourth")]]))
        XCTAssertEqual(blocks[4], .blockquote(blocks: [.paragraph(spans: [.text("Quoted line")])]))
        XCTAssertEqual(blocks[5], .thematicBreak)
        XCTAssertEqual(blocks[6], .codeBlock(language: "swift", code: "let x = 1"))
    }

    func testHandlesUnclosedStreamingFenceAndMultiBacktickInlineCode() {
        let streaming = "Before\n\n```rust\nfn main() {"
        let blocks = MarkdownParser.parse(streaming)
        XCTAssertEqual(blocks, [
            .paragraph(spans: [.text("Before")]),
            .codeBlock(language: "rust", code: "fn main() {"),
        ])

        let inline = MarkdownParser.parseInline("Use ``a `b` c`` here")
        XCTAssertEqual(inline, [
            .text("Use "),
            .code("a `b` c"),
            .text(" here"),
        ])
    }

    func testLinkSchemeFiltering() {
        let safe = MarkdownParser.parseInline("[Docs](https://example.com/docs)")
        XCTAssertEqual(safe, [.link(label: "Docs", url: "https://example.com/docs")])

        let unsafe = MarkdownParser.parseInline("[Click](javascript:alert(1))")
        XCTAssertEqual(unsafe, [.text("[Click](javascript:alert(1))")])

        let dataScheme = MarkdownParser.parseInline("[Img](data:text/html,<script>)")
        XCTAssertEqual(dataScheme, [.text("[Img](data:text/html,<script>)")])
    }

    // MARK: - DiffParser

    func testDetectsAndParsesUnifiedDiff() {
        let patch = """
        diff --git a/foo.swift b/foo.swift
        --- a/foo.swift
        +++ b/foo.swift
        @@ -1,3 +1,3 @@
         let a = 1
        -let b = 2
        +let b = 3
        \\ No newline at end of file
        """

        XCTAssertTrue(DiffParser.looksLikeDiff(patch))
        let lines = DiffParser.parse(patch)
        XCTAssertEqual(lines.map(\.kind), [
            .fileHeader,
            .fileHeader,
            .fileHeader,
            .hunkHeader,
            .context,
            .removed,
            .added,
            .meta,
        ])
        XCTAssertEqual(DiffParser.summarize(lines), DiffSummary(added: 1, removed: 1))
    }

    func testRejectsPlainBulletListAsDiff() {
        let stdout = "- item one\n- item two\n+100 score"
        XCTAssertFalse(DiffParser.looksLikeDiff(stdout))
    }

    func testDecodesDiffStatFromTranscriptJSON() {
        let json = #"{"seq":4,"kind":"tool_call","diff":{"added":12,"removed":5}}"#
        XCTAssertEqual(
            DiffParser.decodeDiffStat(fromTranscriptJSON: json),
            DiffSummary(added: 12, removed: 5)
        )
        XCTAssertNil(DiffParser.decodeDiffStat(fromTranscriptJSON: #"{"kind":"user"}"#))
        XCTAssertNil(DiffParser.decodeDiffStat(fromTranscriptJSON: "not-json"))
    }
}
