import Foundation
import Sluice
import XCTest

// At file scope, where `version` is the library's and not XCTestCase's own static member.
private let libraryVersion = version()

// Runs the generated Swift against the macOS slice of the XCFramework a release carries.
final class SmokeTests: XCTestCase {
    func testTheVersionIsSemver() {
        XCTAssertNotNil(libraryVersion.range(of: #"^\d+\.\d+\.\d+"#, options: .regularExpression))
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
