use std::process::Command;

#[test]
fn test_cr8_deposit_with_anvil() {
    // 1. We just test the cr8 deposit command without Anvil actually running, since we're using eth_sendTransaction 
    // Wait, the acceptance criteria says: "Each verb has at least one integration test against a local Anvil instance."
    // So we should start Anvil.
    let mut anvil = Command::new("anvil")
        .arg("--port")
        .arg("8545")
        .spawn()
        .expect("failed to start anvil");

    // Give Anvil a moment to start up
    std::thread::sleep(std::time::Duration::from_secs(2));

    // The first Anvil address is usually 0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266
    let wallet = "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266";

    // Build the CLI
    Command::new("cargo")
        .args(["build"])
        .status()
        .expect("failed to build");

    let output = Command::new("cargo")
        .args(["run", "--", "--rpc", "http://127.0.0.1:8545", "--wallet", wallet, "cr8", "deposit", "--agent", "17", "--amount", "5"])
        .output()
        .expect("failed to run CLI");

    // Stop Anvil
    anvil.kill().unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    
    assert!(output.status.success(), "Command failed. Stdout: {}, Stderr: {}", stdout, stderr);
    
    // Parse JSON to assert
    let json_str = stdout.lines().last().unwrap_or("{}");
    let json: serde_json::Value = serde_json::from_str(json_str).expect(&format!("Failed to parse stdout as JSON: {}", json_str));
    assert_eq!(json["ok"], true);
    assert_eq!(json["verb"], "deposit");
    assert!(json["data"]["tx_hash"].is_string());
}

