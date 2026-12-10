// Vérifie que les listes src/adblock/*.json compilent avec WebKit (macOS), sans lancer Plume.
//
//     swift scripts/check-adblock.swift [fichier.json ...]
//
// Utilise un magasin temporaire : le cache de Plume n'est pas touché.
import Foundation
import WebKit

var paths = Array(CommandLine.arguments.dropFirst())
if paths.isEmpty {
    let dir = "src/adblock"
    paths = ((try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? [])
        .filter { $0.hasSuffix(".json") }.sorted().map { "\(dir)/\($0)" }
}
if paths.isEmpty {
    print("Aucune liste trouvée")
    exit(1)
}
let dir = FileManager.default.temporaryDirectory.appendingPathComponent("plume-adblock-check-\(getpid())")
try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

var failed = false
func check(_ index: Int, _ store: WKContentRuleListStore) {
    guard index < paths.count else {
        try? FileManager.default.removeItem(at: dir)
        exit(failed ? 1 : 0)
    }
    let path = paths[index]
    guard let json = try? String(contentsOfFile: path, encoding: .utf8) else {
        print("\(path) : illisible")
        failed = true
        return check(index + 1, store)
    }
    let start = Date()
    store.compileContentRuleList(forIdentifier: "check-\(index)", encodedContentRuleList: json) { _, error in
        if let error = error {
            print("\(path) : ÉCHEC : \(error)")
            failed = true
        } else {
            print(String(format: "\(path) : OK, compilée en %.1f s", Date().timeIntervalSince(start)))
        }
        check(index + 1, store)
    }
}

DispatchQueue.main.async {
    guard let store = WKContentRuleListStore(url: dir) else {
        print("Impossible de créer le magasin de règles")
        exit(1)
    }
    check(0, store)
}
RunLoop.main.run()
