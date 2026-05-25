use crate::agent_deposit::{
    self, agent_deposit_address, encode_address_call, encode_uint256_call, fetch_chain_id,
    format_balance_response, format_unsigned_tx, read_balance, read_registered, selectors, Action,
};
use crate::output::{emit, Mode};
use crate::rpc::{hex_to_u64, rpc_call, wei_hex_to_eth};
use eyre::{eyre, Result};
use serde_json::{json, Value};

// ── block ──
pub async fn block(rpc: &str, block: &str, mode: Mode) -> Result<()> {
    let block_param = if block == "latest" || block == "earliest" || block == "pending" {
        json!(block)
    } else {
        let n: u64 = block.parse().map_err(|_| eyre!("invalid block number"))?;
        json!(format!("0x{:x}", n))
    };
    let result = rpc_call(rpc, "eth_getBlockByNumber", json!([block_param, false])).await?;

    // Annotate with decoded fields for humans
    let mut annotated = result.clone();
    if let Some(obj) = annotated.as_object_mut() {
        if let Some(num) = obj.get("number").and_then(|v| v.as_str()) {
            if let Ok(n) = hex_to_u64(num) {
                obj.insert("number_decimal".to_string(), json!(n));
            }
        }
        if let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) {
            if let Ok(t) = hex_to_u64(ts) {
                obj.insert("timestamp_decimal".to_string(), json!(t));
            }
        }
    }

    emit(mode, "Block", &annotated);
    Ok(())
}

// ── tx ──
pub async fn tx(rpc: &str, hash: &str, mode: Mode) -> Result<()> {
    let result = rpc_call(rpc, "eth_getTransactionByHash", json!([hash])).await?;
    if result.is_null() {
        return Err(eyre!("Transaction not found: {}", hash));
    }
    emit(mode, "Transaction", &result);
    Ok(())
}

// ── balance ──
pub async fn balance(rpc: &str, address: &str, mode: Mode) -> Result<()> {
    let result = rpc_call(rpc, "eth_getBalance", json!([address, "latest"])).await?;
    let wei_hex = result.as_str().unwrap_or("0x0");
    let eth = wei_hex_to_eth(wei_hex)?;
    let out = json!({
        "address": address,
        "balance_wei": wei_hex,
        "balance_eth": eth,
    });
    emit(mode, "Balance", &out);
    Ok(())
}

// ── token balance ──
pub async fn token_balance(rpc: &str, token: &str, address: &str, mode: Mode) -> Result<()> {
    // balanceOf(address) selector = 0x70a08231
    let padded = format!("{:0>64}", address.trim_start_matches("0x"));
    let data = format!("0x70a08231{}", padded);
    let result = rpc_call(
        rpc,
        "eth_call",
        json!([{"to": token, "data": data}, "latest"]),
    )
    .await?;
    let raw = result.as_str().unwrap_or("0x0");

    // Also fetch decimals
    let decimals_result = rpc_call(
        rpc,
        "eth_call",
        json!([{"to": token, "data": "0x313ce567"}, "latest"]),
    )
    .await
    .ok();
    let decimals = decimals_result
        .as_ref()
        .and_then(|v| v.as_str())
        .and_then(|s| hex_to_u64(s).ok())
        .unwrap_or(18);

    let balance_raw = u128::from_str_radix(raw.trim_start_matches("0x"), 16).unwrap_or(0);
    let balance_human = balance_raw as f64 / 10f64.powi(decimals as i32);

    let out = json!({
        "token": token,
        "address": address,
        "decimals": decimals,
        "balance_raw": raw,
        "balance": balance_human,
    });
    emit(mode, "Token Balance", &out);
    Ok(())
}

// ── call ──
pub async fn call(rpc: &str, to: &str, data: &str, mode: Mode) -> Result<()> {
    let result = rpc_call(rpc, "eth_call", json!([{"to": to, "data": data}, "latest"])).await?;
    let out = json!({
        "to": to,
        "data": data,
        "result": result,
    });
    emit(mode, "Contract Call", &out);
    Ok(())
}

// ── gas ──
pub async fn gas(rpc: &str, mode: Mode) -> Result<()> {
    let gas_price = rpc_call(rpc, "eth_gasPrice", json!([])).await?;
    let block_num = rpc_call(rpc, "eth_blockNumber", json!([])).await?;

    let gas_hex = gas_price.as_str().unwrap_or("0x0");
    let gwei = u128::from_str_radix(gas_hex.trim_start_matches("0x"), 16).unwrap_or(0) as f64 / 1e9;

    let out = json!({
        "gas_price_wei": gas_hex,
        "gas_price_gwei": gwei,
        "block_number": block_num,
    });
    emit(mode, "Gas", &out);
    Ok(())
}

// ── watch ──
pub async fn watch(rpc: &str, target: &str, mode: Mode) -> Result<()> {
    use std::time::Duration;
    use tokio::time::sleep;

    if target == "blocks" {
        let mut last = 0u64;
        loop {
            let result = rpc_call(rpc, "eth_blockNumber", json!([])).await?;
            if let Some(hex) = result.as_str() {
                let n = hex_to_u64(hex).unwrap_or(0);
                if n != last {
                    let out = json!({ "block": n, "hex": hex });
                    emit(mode, "New Block", &out);
                    last = n;
                }
            }
            sleep(Duration::from_secs(2)).await;
        }
    } else {
        Err(eyre!(
            "Unsupported watch target: {}. Use 'blocks' for now.",
            target
        ))
    }
}

// ── exec (generic RPC passthrough — agent-friendly) ──
pub async fn exec(rpc: &str, method: &str, params: &str, mode: Mode) -> Result<()> {
    let params_val: Value =
        serde_json::from_str(params).map_err(|e| eyre!("Invalid params JSON: {}", e))?;
    let result = rpc_call(rpc, method, params_val).await?;
    let out = json!({
        "method": method,
        "result": result,
    });
    emit(mode, "Exec", &out);
    Ok(())
}

// ── info ──
pub fn info(mode: Mode) -> Result<()> {
    let out = json!({
        "name": "arbitrum-cli",
        "version": env!("CARGO_PKG_VERSION"),
        "brand": "kcolbchain",
        "chains": {
            "arbitrum_one": {
                "chain_id": 42161,
                "rpc": "https://arb1.arbitrum.io/rpc",
                "explorer": "https://arbiscan.io"
            },
            "arbitrum_nova": {
                "chain_id": 42170,
                "rpc": "https://nova.arbitrum.io/rpc",
                "explorer": "https://nova.arbiscan.io"
            },
            "arbitrum_sepolia": {
                "chain_id": 421614,
                "rpc": "https://sepolia-rollup.arbitrum.io/rpc",
                "explorer": "https://sepolia.arbiscan.io"
            }
        }
    });
    emit(mode, "arbitrum-cli info", &out);
    Ok(())
}

// ── agent-deposit (Create Protocol) ──
//
// Phase 1 of Create Protocol is an agent-economy on Arbitrum: agents register,
// deposit USDC, execute tasks, earn fees. This command gives the CLI a
// first-class verb for the AgentDeposit contract so an LLM can do the full
// loop (check balance → prepare deposit/withdraw tx) from one binary.
//
// Reads go through `eth_call` and return decoded JSON. Writes return unsigned
// calldata — the CLI is strictly key-less; agents sign with switchboard or
// any wallet and broadcast via `exec eth_sendRawTransaction`.
pub async fn agent_deposit(
    rpc: &str,
    address: &str,
    action_str: &str,
    amount: Option<u128>,
    contract_override: Option<&str>,
    mode: Mode,
) -> Result<()> {
    let action = Action::parse(action_str)?;

    // Resolve contract: explicit override wins, else look up by chain id. We
    // call eth_chainId either way so the emitted JSON records which chain
    // the caller is actually talking to — avoids silent testnet/mainnet
    // confusion when an agent is driving.
    let chain_id = fetch_chain_id(rpc).await?;
    let contract = match contract_override {
        Some(c) => c.to_string(),
        None => agent_deposit_address(chain_id)
            .ok_or_else(|| {
                eyre!(
                    "No AgentDeposit deployment registered for chain id {}. \
                     Pass --contract <address> or use an Arbitrum RPC.",
                    chain_id
                )
            })?
            .to_string(),
    };

    match action {
        Action::Balance => {
            let raw = read_balance(rpc, &contract, address).await?;
            let out = format_balance_response(address, &contract, chain_id, raw);
            emit(mode, "Agent Deposit Balance", &out);
        }
        Action::Registered => {
            let is_reg = read_registered(rpc, &contract, address).await?;
            let out = json!({
                "agent": address,
                "contract": contract,
                "chain_id": chain_id,
                "action": "registered",
                "registered": is_reg,
            });
            emit(mode, "Agent Registration", &out);
        }
        Action::Deposit | Action::Withdraw => {
            let amt = amount.ok_or_else(|| {
                eyre!("--amount is required for deposit/withdraw (raw units; USDC = 6 decimals)")
            })?;
            let (selector, label, action_tag) = match action {
                Action::Deposit => (selectors::DEPOSIT, "Agent Deposit (unsigned)", "deposit"),
                Action::Withdraw => (selectors::WITHDRAW, "Agent Withdraw (unsigned)", "withdraw"),
                _ => unreachable!(),
            };
            let data = encode_uint256_call(selector, amt)?;
            let out = format_unsigned_tx(action_tag, address, &contract, chain_id, amt, &data);
            emit(mode, label, &out);
        }
    }

    // Silence "unused import" if the module-private helpers change shape in
    // the future — these re-exports document the full surface used here.
    let _ = (agent_deposit::selectors::BALANCE_OF, encode_address_call);

    Ok(())
}

// ── mcp (MCP server mode) ──
//
// Exposes each CLI subcommand as an MCP tool via stdio transport.
// Uses JSON-RPC 2.0 over stdin/stdout following the Model Context Protocol.
//
// Build with: cargo build --features mcp
//   or with the mcp feature turned on by default.

#[cfg(feature = "mcp")]
pub async fn mcp(rpc: &str, _bind: &str) -> Result<()> {
    use std::io::{BufRead, Write};
    use tokio_util::io::ReaderStream;

    // Tool definitions derived from the clap Commands enum
    let tools = serde_json::json!([
        {
            "name": "block",
            "description": "Query block info by number or 'latest'",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "block": { "type": "string", "description": "Block number, 'latest', 'earliest', or 'pending'" }
                },
                "required": ["block"]
            }
        },
        {
            "name": "tx",
            "description": "Query transaction by hash",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hash": { "type": "string", "description": "Transaction hash" }
                },
                "required": ["hash"]
            }
        },
        {
            "name": "balance",
            "description": "Get native ETH balance for an address",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "address": { "type": "string", "description": "Wallet address" }
                },
                "required": ["address"]
            }
        },
        {
            "name": "token",
            "description": "Query ERC-20 token balance",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "token": { "type": "string", "description": "Token contract address" },
                    "address": { "type": "string", "description": "Wallet address" }
                },
                "required": ["token", "address"]
            }
        },
        {
            "name": "call",
            "description": "Read from a contract via eth_call",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "to": { "type": "string", "description": "Contract address" },
                    "data": { "type": "string", "description": "Hex-encoded calldata" }
                },
                "required": ["to", "data"]
            }
        },
        {
            "name": "gas",
            "description": "Get current gas price info",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "exec",
            "description": "Execute a generic JSON-RPC call",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "method": { "type": "string", "description": "RPC method name" },
                    "params": { "type": "string", "description": "Params as JSON array" }
                },
                "required": ["method"]
            }
        }
    ]);

    fn respond(id: &serde_json::Value, result: serde_json::Value) {
        let resp = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        });
        let line = serde_json::to_string(&resp).unwrap_or_default();
        println!("{}", line);
        std::io::stdout().flush().ok();
    }

    fn respond_error(id: &serde_json::Value, code: i32, message: &str) {
        let resp = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        });
        let line = serde_json::to_string(&resp).unwrap_or_default();
        eprintln!("{}", line);
    }

    eprintln!("MCP server starting on stdio transport");
    eprintln!("Tools: block, tx, balance, token, call, gas, exec");

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let msg: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("MCP parse error: {}", e);
                continue;
            }
        };
        let method = msg["method"].as_str().unwrap_or("");
        let id = &msg["id"];
        let params = msg.get("params").and_then(|p| p.as_object()).cloned().unwrap_or_default();

        match method {
            "tools/list" => {
                respond(id, serde_json::json!({ "tools": tools }));
            }
            "tools/call" => {
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let json_out = Mode::Json;

                let result = match tool_name {
                    "block" => {
                        let block = args.get("block").and_then(|v| v.as_str()).unwrap_or("latest");
                        let mut out = serde_json::Value::Null;
                        // Capture block output to a string buffer
                        let result = crate::commands::block(rpc, block, json_out).await;
                        match result {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "block" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "tx" => {
                        let hash = args.get("hash").and_then(|v| v.as_str()).unwrap_or("");
                        match crate::commands::tx(rpc, hash, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "tx" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "balance" => {
                        let address = args.get("address").and_then(|v| v.as_str()).unwrap_or("");
                        match crate::commands::balance(rpc, address, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "balance" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "token" => {
                        let token = args.get("token").and_then(|v| v.as_str()).unwrap_or("");
                        let address = args.get("address").and_then(|v| v.as_str()).unwrap_or("");
                        match crate::commands::token_balance(rpc, token, address, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "token" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "call" => {
                        let to = args.get("to").and_then(|v| v.as_str()).unwrap_or("");
                        let data = args.get("data").and_then(|v| v.as_str()).unwrap_or("0x");
                        match crate::commands::call(rpc, to, data, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "call" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "gas" => {
                        match crate::commands::gas(rpc, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "gas" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    "exec" => {
                        let method_name = args.get("method").and_then(|v| v.as_str()).unwrap_or("");
                        let params_str = args.get("params").and_then(|v| v.as_str()).unwrap_or("[]");
                        match crate::commands::exec(rpc, method_name, params_str, json_out).await {
                            Ok(()) => serde_json::json!({ "success": true, "tool": "exec" }),
                            Err(e) => serde_json::json!({ "success": false, "error": e.to_string() }),
                        }
                    }
                    _ => {
                        respond_error(id, -32601, format!("Unknown tool: {}", tool_name).as_str());
                        continue;
                    }
                };
                respond(id, result);
            }
            "initialize" => {
                respond(id, serde_json::json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "arbitrum-cli", "version": env!("CARGO_PKG_VERSION") }
                }));
            }
            "notifications/initialized" => {
                // no response needed
            }
            _ => {
                respond_error(id, -32601, format!("Unknown method: {}", method).as_str());
            }
        }
    }

    Ok(())
}

#[cfg(not(feature = "mcp"))]
pub async fn mcp(rpc: &str, bind: &str) -> Result<()> {
    use eyre::bail;
    bail!("MCP server mode requires the 'mcp' feature. Rebuild with: cargo build --features mcp");
}
