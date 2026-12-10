// Vérifie que src/adblock-rules.json compile avec WebKit (macOS), sans lancer Plume.
//
//     swift scripts/check-adblock.swift [chemin/vers/rules.json]
//
// Utilise un magasin temporaire : le cache de Plume n'est pas touché.
import Foundation
import WebKit

let path = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "src/adblock-rules.json"
guard let json = try? String(contentsOfFile: path, encoding: .utf8) else {
    print("Impossible de lire \(path)")
    exit(1)
}
let dir = FileManager.default.temporaryDirectory.appendingPathComponent("plume-adblock-check-\(getpid())")
try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

let start = Date()
DispatchQueue.main.async {
    guard let store = WKContentRuleListStore(url: dir) else {
        print("Impossible de créer le magasin de règles")
        exit(1)
    }
    store.compileContentRuleList(forIdentifier: "check", encodedContentRuleList: json) { list, error in
        try? FileManager.default.removeItem(at: dir)
        if let error = error {
            print("ÉCHEC : \(error)")
            exit(1)
        }
        print(String(format: "OK : liste compilée en %.1f s", Date().timeIntervalSince(start)), list != nil ? "" : "(vide)")
        exit(0)
    }
}
RunLoop.main.run()
