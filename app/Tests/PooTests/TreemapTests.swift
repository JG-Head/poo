import CoreGraphics
import XCTest
@testable import Poo

final class TreemapTests: XCTestCase {
    func testProportionalRectanglesInsideBoundsWithoutOverlap() {
        let values: [UInt64] = [8, 41, 5, 23, 16, 7]
        let total = Double(values.reduce(0, +))
        for bounds in [CGRect(x: 9, y: 12, width: 300, height: 180), CGRect(x: 9, y: 12, width: 180, height: 300)] {
            let rects = squarifiedTreemap(values, in: bounds)
            XCTAssertEqual(rects.count, values.count)
            for (i, rect) in rects.enumerated() {
                XCTAssertEqual(rect.width * rect.height, bounds.width * bounds.height * Double(values[i]) / total, accuracy: 1e-8)
                XCTAssertGreaterThanOrEqual(rect.minX, bounds.minX - 1e-8)
                XCTAssertGreaterThanOrEqual(rect.minY, bounds.minY - 1e-8)
                XCTAssertLessThanOrEqual(rect.maxX, bounds.maxX + 1e-8)
                XCTAssertLessThanOrEqual(rect.maxY, bounds.maxY + 1e-8)
                for other in rects.dropFirst(i + 1) {
                    let overlap = rect.intersection(other)
                    XCTAssertTrue(overlap.isNull || overlap.width * overlap.height < 1e-8)
                }
            }
        }
    }

    func testZeroAndEmptyInput() {
        let bounds = CGRect(x: 4, y: 5, width: 40, height: 30)
        XCTAssertEqual(squarifiedTreemap([], in: bounds), [])
        XCTAssertEqual(squarifiedTreemap([0, 0], in: bounds), [.zero, .zero])
        XCTAssertEqual(squarifiedTreemap([0, 3, 0], in: bounds), [.zero, bounds, .zero])
        XCTAssertEqual(squarifiedTreemap([2], in: .zero), [.zero])
    }
}
