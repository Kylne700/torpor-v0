use std::fs;
use std::path::PathBuf;

use serde_json::Value;

fn repo_path(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn json_file(path: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(repo_path(path)).unwrap()).unwrap()
}

#[test]
fn claude_plugin_manifest_reuses_shared_torpor_assets() {
    let manifest = json_file("plugins/torpor/.claude-plugin/plugin.json");
    let mcp = json_file("plugins/torpor/.mcp.json");
    let hooks = json_file("plugins/torpor/hooks/hooks.json");

    assert_eq!(manifest["name"], "torpor");
    assert_eq!(manifest["author"]["name"], "Kylne700");
    assert!(repo_path("plugins/torpor/skills/torpor/SKILL.md").is_file());
    assert_eq!(mcp["mcpServers"]["torpor"]["command"], "torpor");
    assert_eq!(mcp["mcpServers"]["torpor"]["args"][0], "mcp");
    assert_eq!(
        hooks["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
        "torpor claude-hook-mark-dirty"
    );
    assert_eq!(
        hooks["hooks"]["Stop"][0]["hooks"][0]["command"],
        "torpor claude-hook-stop"
    );
}
