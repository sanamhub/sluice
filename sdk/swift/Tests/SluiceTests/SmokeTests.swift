import Foundation
import Sluice
import XCTest

// Runs the generated Swift against the macOS slice of the XCFramework a release carries.
final class SmokeTests: XCTestCase {
    func testTheVersionIsSemver() {
        XCTAssertNotNil(version().range(of: #"^\d+\.\d+\.\d+"#, options: .regularExpression))
    }

    func testABadTicketThrowsAPolicyError() throws {
        let client = try Sluice(config: Config())
        XCTAssertThrowsError(try client.receive(ticket: "not a ticket", out: ".")) { error in
            guard let error = error as? SluiceError, case .Policy = error else {
                return XCTFail("expected a policy error, got \(error)")
            }
        }
    }
}
