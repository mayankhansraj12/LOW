import Foundation
import LowClient
import Testing

@Suite("LineReader")
struct LineReaderTests {
    private func lines(
        _ chunks: [String], limit: Int = 1 << 20, overflow: LineReader.Overflow = .drop
    )
        -> (lines: [String], rest: String?, oversized: Int)
    {
        var reader = LineReader(limit: limit, overflow: overflow)
        var out: [String] = []
        for chunk in chunks {
            out += reader.feed(Data(chunk.utf8)).map { String(decoding: $0, as: UTF8.self) }
        }
        let rest = reader.finish().map { String(decoding: $0, as: UTF8.self) }
        return (out, rest, reader.oversized)
    }

    @Test("lines split on \\n wherever the chunks end; \\r\\n and empty lines are handled")
    func splitting() {
        #expect(lines(["a\nbb\n", "ccc\n"]).lines == ["a", "bb", "ccc"])
        #expect(lines(["ab", "c\nd", "e\n"]).lines == ["abc", "de"])
        #expect(lines(["one\r", "\ntwo\r\n"]).lines == ["one", "two"])
        #expect(lines(["\n\n\r\nx\n\n"]).lines == ["x"])
        #expect(lines(["", "a", "", "\n"]).lines == ["a"])
        #expect(lines(["tail without newline"]).rest == "tail without newline")
        #expect(lines(["done\n"]).rest == nil)
    }

    @Test("every split of a stream gives the same lines")
    func everySplit() {
        let text = "{\"id\":1}\r\n\n{\"method\":\"x\"}\nlast"
        let bytes = Array(text.utf8)
        for cut in 0...bytes.count {
            let chunks = [
                String(decoding: bytes[..<cut], as: UTF8.self),
                String(decoding: bytes[cut...], as: UTF8.self),
            ]
            let r = lines(chunks)
            #expect(r.lines == ["{\"id\":1}", "{\"method\":\"x\"}"], "cut at \(cut)")
            #expect(r.rest == "last", "cut at \(cut)")
        }
    }

    @Test("a 5 MB line in 4 KB chunks arrives whole, read in one pass")
    func bigLine() {
        let big = Data(repeating: UInt8(ascii: "x"), count: 5_000_000)
        var stream = Data("before\n".utf8)
        stream.append(big)
        stream.append(contentsOf: Array("\nafter\n".utf8))
        var reader = LineReader()
        var got: [Data] = []
        let start = ContinuousClock.now
        stream.withUnsafeBytes { all in
            var offset = 0
            while offset < all.count {
                let n = min(4096, all.count - offset)
                reader.feed(UnsafeRawBufferPointer(rebasing: all[offset..<(offset + n)])) {
                    got.append($0)
                }
                offset += n
            }
        }
        let took = ContinuousClock.now - start
        #expect(got.count == 3)
        #expect(got[1] == big)
        #expect(got[2] == Data("after".utf8))
        // One pass over the bytes: far below a second even in a debug build.
        #expect(took < .seconds(1))
    }

    @Test("a line over the limit is dropped, or cut for logs, and the next one is read")
    func oversized() {
        let long = String(repeating: "z", count: 50)
        let dropped = lines(
            ["ok\n", String(long.prefix(20)), String(long.dropFirst(20)) + "\nnext\n"], limit: 10)
        #expect(dropped.lines == ["ok", "next"])
        #expect(dropped.oversized == 1)

        let inOneChunk = lines(["\(long)\nnext\n\(long)"], limit: 10)
        #expect(inOneChunk.lines == ["next"])
        #expect(inOneChunk.rest == nil)
        #expect(inOneChunk.oversized == 2)

        let cut = lines(
            ["0123456789abc\nshort\n0123", "456789XYZ"], limit: 10, overflow: .truncate)
        #expect(cut.lines == ["0123456789", "short"])
        #expect(cut.rest == "0123456789")
        #expect(cut.oversized == 2)

        // Exactly at the limit is fine.
        #expect(lines(["0123456789\n"], limit: 10).lines == ["0123456789"])
    }
}
