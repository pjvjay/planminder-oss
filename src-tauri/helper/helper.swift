// planminder-helper: the two things PlanMinder asks macOS for, printed as JSON.
//
//   planminder-helper front
//       The app in front: its name and bundle identifier. PlanMinder uses it to
//       hand the focus back after a ring. Needs no permission.
//   planminder-helper travel --from <place> --to <place> [--mode driving|walking|transit] [--near <place>]
//       How long it takes to get from one place to the other, from Apple's
//       maps service. The place texts are sent to Apple. --near is the user's
//       home or office, used to pick the right "City Gym" among many.
//
// Only `travel` uses the network. The Rust side (src/helper.rs) runs this
// program as a child process.

import AppKit
import Foundation
import MapKit

struct FrontApp: Codable {
    var name: String
    var bundleId: String
}

struct TravelAnswer: Codable {
    var minutes: Int?
    var km: Double?
    /// What the maps service took each text to mean, for the user to check.
    var fromName: String?
    var toName: String?
    var error: String?
}

func value(after flag: String, in args: [String]) -> String? {
    guard let index = args.firstIndex(of: flag), index + 1 < args.count else { return nil }
    return args[index + 1]
}

/// The best match for a place text, looked for around `near` if that is given.
func findPlace(_ text: String, near: CLLocationCoordinate2D?) async -> MKMapItem? {
    let request = MKLocalSearch.Request()
    request.naturalLanguageQuery = text
    if let near {
        request.region = MKCoordinateRegion(center: near, latitudinalMeters: 80_000, longitudinalMeters: 80_000)
    }
    return try? await MKLocalSearch(request: request).start().mapItems.first
}

func placeName(_ item: MKMapItem) -> String {
    let parts = [item.name, item.placemark.locality].compactMap { $0 }.filter { !$0.isEmpty }
    var seen: [String] = []
    for part in parts where !seen.contains(part) { seen.append(part) }
    return seen.joined(separator: ", ")
}

func travelTime(from: String, to: String, mode: String, near: String?) async -> TravelAnswer {
    var answer = TravelAnswer()
    var anchor: CLLocationCoordinate2D?
    if let near, !near.isEmpty {
        anchor = await findPlace(near, near: nil)?.placemark.coordinate
    }
    guard let origin = await findPlace(from, near: anchor) else {
        answer.error = "\"\(from)\" was not found on the map"
        return answer
    }
    // The destination is most likely near where the trip starts.
    guard let destination = await findPlace(to, near: anchor ?? origin.placemark.coordinate) else {
        answer.error = "\"\(to)\" was not found on the map"
        return answer
    }
    answer.fromName = placeName(origin)
    answer.toName = placeName(destination)
    let request = MKDirections.Request()
    request.source = origin
    request.destination = destination
    switch mode {
    case "walking": request.transportType = .walking
    case "transit": request.transportType = .transit
    default: request.transportType = .automobile
    }
    do {
        let eta = try await MKDirections(request: request).calculateETA()
        answer.minutes = max(1, Int((eta.expectedTravelTime / 60).rounded()))
        answer.km = (eta.distance / 100).rounded() / 10
    } catch {
        answer.error = "no route was found (\(error.localizedDescription))"
    }
    return answer
}

func printJSON<T: Encodable>(_ value: T) {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys]
    if let data = try? encoder.encode(value) {
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write("\n".data(using: .utf8)!)
    }
}

func fail(_ message: String, code: Int32) -> Never {
    FileHandle.standardError.write("\(message)\n".data(using: .utf8)!)
    exit(code)
}

@main
struct Helper {
    static func main() async {
        let args = Array(CommandLine.arguments.dropFirst())
        switch args.first {
        case "front":
            let front = NSWorkspace.shared.frontmostApplication
            printJSON(FrontApp(name: front?.localizedName ?? "", bundleId: front?.bundleIdentifier ?? ""))
        case "travel":
            guard let from = value(after: "--from", in: args), let to = value(after: "--to", in: args) else {
                fail("travel needs --from <place> and --to <place>", code: 2)
            }
            printJSON(
                await travelTime(
                    from: from, to: to,
                    mode: value(after: "--mode", in: args) ?? "driving",
                    near: value(after: "--near", in: args)))
        default:
            fail(
                "usage: planminder-helper front | travel --from <place> --to <place> [--mode driving|walking|transit] [--near <place>]",
                code: 2)
        }
    }
}
