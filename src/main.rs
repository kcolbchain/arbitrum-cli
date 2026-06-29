use clap::{CommandFactory, Parser, Subcommand};

mod agent_deposit;
mod commands;
mod mcp;
mod output;
mod rpc;

#[derive(Parser)]
#[command(
    name = "arbitrum-cli",
    version,
    about = "Agent-first Arbitrum CLI — JSON in, JSON out, MCP-compatible",
    long_about = "A single Rust binary to query Arbitrum, interact with contracts, monitor events, and expose an MCP server for AI agents. Default output is JSON (agent-friendly). Use --human for pretty terminal output."
)]
struct Cli {
    /// RPC URL (default: https://arb1.arbitrum.io/rpc)
    #[arg(long, global = true, env = "ARBITRUM_RPC_URL")]
    rpc: Option<String>,

    /// Pretty-print output for humans instead of raw JSON
    #[arg(long, global = true)]
    human: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Query block info by number or "latest"
    Block {
        /// Block number (or "latest", "earliest", "pending")
        block: String,
    },

    /// Query transaction by hash
    Tx {
        /// Transaction hash
        hash: String,
    },

    /// Get native ETH balance for an address
    Balance {
        /// Wallet address
        address: String,
    },

    /// Query ERC-20 token balance
    Token {
        /// Token contract address
        token: String,

        /// Wallet address to query
        address: String,
    },

    /// Read from a contract (eth_call)
    Call {
        /// Contract address
        to: String,

        /// Calldata (hex-encoded)
        #[arg(long)]
        data: String,
    },

    /// Get current gas price info
    Gas,

    /// Stream new blocks (polling)
    Watch {
        /// What to watch: blocks, pending, or an address
        target: String,
    },

    /// Execute a generic JSON-RPC call (agent-friendly)
    Exec {
        /// RPC method name (e.g., eth_blockNumber)
        method: String,

        /// Params as JSON array
        #[arg(long, default_value = "[]")]
        params: String,
    },

    /// Start an MCP server (over stdio) exposing arbitrum-cli as tools for AI agents
    ///
    /// Speaks the Model Context Protocol over JSON-RPC 2.0 on stdin/stdout —
    /// the transport MCP hosts (Claude Desktop, Cursor, …) use to launch tool
    /// servers. Handles initialize, tools/list, and tools/call.
    Mcp,

    /// Interact with Create Protocol AgentDeposit on Arbitrum
    ///
    /// Read agent balance / registration state, or produce unsigned calldata
    /// for deposit/withdraw (sign + broadcast externally — the CLI never
    /// touches keys).
    AgentDeposit {
        /// Agent wallet address (the EOA that registers + deposits)
        address: String,

        /// What to do: balance | deposit | withdraw | registered
        #[arg(long, default_value = "balance")]
        action: String,

        /// Amount in raw on-chain units (USDC = 6 decimals; 1 USDC = 1000000).
        /// Required for deposit / withdraw.
        #[arg(long)]
        amount: Option<u128>,

        /// Override the AgentDeposit contract address (advanced; defaults to
        /// the deployment registered for the connected chain).
        #[arg(long)]
        contract: Option<String>,
    },

    /// Print supported chains and info
    Info,
}

#[tokio::main]
async fn main() -> eyre::Result<()> {
    let cli = Cli::parse();
    let rpc_url = cli
        .rpc
        .unwrap_or_else(|| "https://arb1.arbitrum.io/rpc".to_string());
    let out_mode = if cli.human {
        output::Mode::Human
    } else {
        output::Mode::Json
    };

    match cli.command {
        Commands::Block { block } => commands::block(&rpc_url, &block, out_mode).await?,
        Commands::Tx { hash } => commands::tx(&rpc_url, &hash, out_mode).await?,
        Commands::Balance { address } => commands::balance(&rpc_url, &address, out_mode).await?,
        Commands::Token { token, address } => {
            commands::token_balance(&rpc_url, &token, &address, out_mode).await?
        }
        Commands::Call { to, data } => commands::call(&rpc_url, &to, &data, out_mode).await?,
        Commands::Gas => commands::gas(&rpc_url, out_mode).await?,
        Commands::Watch { target } => commands::watch(&rpc_url, &target, out_mode).await?,
        Commands::Exec { method, params } => {
            commands::exec(&rpc_url, &method, &params, out_mode).await?
        }
        Commands::Mcp => commands::mcp(&rpc_url).await?,
        Commands::AgentDeposit {
            address,
            action,
            amount,
            contract,
        } => {
            commands::agent_deposit(
                &rpc_url,
                &address,
                &action,
                amount,
                contract.as_deref(),
                out_mode,
            )
            .await?
        }
        Commands::Info => commands::info(out_mode, Cli::command())?,
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_inventory_starts_with_arbitrum_one() {
        let inventory = commands::info_inventory(Cli::command());
        assert_eq!(inventory["chains"][0]["chain_id"], 42161);
    }

    #[test]
    fn info_inventory_includes_every_clap_subcommand() {
        let command = Cli::command();
        let expected: Vec<String> = command
            .get_subcommands()
            .map(|subcommand| subcommand.get_name().to_string())
            .collect();
        let inventory = commands::info_inventory(command);
        let actual: Vec<String> = inventory["subcommands"]
            .as_array()
            .expect("subcommands array")
            .iter()
            .map(|subcommand| {
                subcommand["name"]
                    .as_str()
                    .expect("subcommand name")
                    .to_string()
            })
            .collect();

        assert_eq!(actual, expected);
        assert!(actual.iter().any(|name| name == "agent-deposit"));
        assert!(actual.iter().any(|name| name == "info"));
    }
}
