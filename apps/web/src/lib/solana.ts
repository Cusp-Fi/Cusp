import {
  Connection,
  PublicKey,
  Transaction,
  VersionedTransaction,
  SystemProgram,
  LAMPORTS_PER_SOL,
} from "@solana/web3.js";
import {
  createTransferInstruction,
  getAssociatedTokenAddress,
  getAccount,
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountInstruction,
  TokenAccountNotFoundError,
} from "@solana/spl-token";
import {
  SOLANA_RPC_URL,
  USDC_MINT_ADDRESS,
  USDT_MINT_ADDRESS,
  MAINNET_RPC_URL,
  MAINNET_USDC_MINT,
  MAINNET_USDT_MINT,
  EARN_VAULT_PROGRAM_ID,
  EARN_VAULT_STATE,
  CUSDT_MINT,
  EARN_VAULT_USDC_ATA,
  isTestnet,
} from "./network-config";

const RPC_URL = SOLANA_RPC_URL;
const DEVNET_VAULT_DEFAULTS = {
  vaultState: "5szLQH1949L6Kw71EyPYBDSY3aieVMRZC8okt9w1H5Xx",
  cusdcMint: "EUiFn375xqWYFkGeLQUgBhhBcKXLFsrTDyzWaXs338Tt",
  vaultUsdcAccount: "F2QFXkrx4FCN38SqCp63upExKm9HCzNsqPujdU7fnPd7",
} as const;

let _connection: Connection | null = null;
let _mainnetConnection: Connection | null = null;

export function getConnection(): Connection {
  if (!_connection) {
    _connection = new Connection(RPC_URL, "confirmed");
  }
  return _connection;
}

/** Mainnet connection — used for DFlow trades and mainnet vault balance */
export function getMainnetConnection(): Connection {
  if (!_mainnetConnection) {
    console.log("[solana] Creating mainnet connection:", MAINNET_RPC_URL.replace(/api-key=.*/, "api-key=***"));
    _mainnetConnection = new Connection(MAINNET_RPC_URL, "confirmed");
  }
  return _mainnetConnection;
}

export function getEarnVaultConnection(): Connection {
  return isTestnet ? getConnection() : getMainnetConnection();
}

function summarizeSimulationLogs(logs: string[] | null | undefined): string {
  if (!logs?.length) return "";

  const importantLogs = logs.filter((log) => {
    const lower = log.toLowerCase();
    return (
      lower.includes("error") ||
      lower.includes("failed") ||
      lower.includes("insufficient") ||
      lower.includes("custom program error") ||
      lower.includes("slippage") ||
      lower.includes("owner") ||
      lower.includes("account")
    );
  });

  return (importantLogs.length ? importantLogs : logs.slice(-8)).join(" | ");
}

export async function assertVersionedTransactionSimulation(
  tx: VersionedTransaction,
  connection: Connection
): Promise<void> {
  const simulation = await connection.simulateTransaction(tx, {
    sigVerify: false,
    replaceRecentBlockhash: true,
    commitment: "confirmed",
    innerInstructions: true,
  });

  if (!simulation.value.err) return;

  const err =
    typeof simulation.value.err === "string"
      ? simulation.value.err
      : JSON.stringify(simulation.value.err);
  const logs = summarizeSimulationLogs(simulation.value.logs);
  throw new Error(
    logs ? `Transaction simulation failed: ${err}. ${logs}` : `Transaction simulation failed: ${err}`
  );
}

export const USDC_MINT = new PublicKey(USDC_MINT_ADDRESS);
export const MAINNET_USDC = new PublicKey(MAINNET_USDC_MINT);
export const USDT_MINT = new PublicKey(USDT_MINT_ADDRESS);
export const MAINNET_USDT = new PublicKey(MAINNET_USDT_MINT);

// ── Earn Vault PDA exports ──────────────────────────────────────────────────

export const EARN_VAULT_STATE_PDA = EARN_VAULT_STATE;
export const CUSDT_MINT_PDA = CUSDT_MINT;
export const EARN_VAULT_USDC_ATA_PDA = EARN_VAULT_USDC_ATA;
export const EARN_VAULT_PROGRAM = EARN_VAULT_PROGRAM_ID;

function resolveVaultAddress(
  explicitValue: string | undefined,
  fallbackValue: string
): PublicKey | null {
  const resolved = explicitValue || (isTestnet ? fallbackValue : "");
  return resolved ? new PublicKey(resolved) : null;
}

export function getCusdcMint(): PublicKey | null {
  return resolveVaultAddress(
    import.meta.env.VITE_CUSDC_MINT,
    DEVNET_VAULT_DEFAULTS.cusdcMint
  );
}

export function getVaultPublicKey(): PublicKey | null {
  return resolveVaultAddress(
    import.meta.env.VITE_VAULT_PUBLIC_KEY,
    DEVNET_VAULT_DEFAULTS.vaultState
  );
}

export function getVaultUsdcAccount(): PublicKey | null {
  return resolveVaultAddress(
    import.meta.env.VITE_VAULT_USDC_ACCOUNT,
    DEVNET_VAULT_DEFAULTS.vaultUsdcAccount
  );
}

export async function getTokenBalance(
  owner: PublicKey,
  mint: PublicKey
): Promise<number> {
  const connection = getConnection();
  try {
    const ata = await getAssociatedTokenAddress(
      mint,
      owner,
      true,
      TOKEN_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    );
    const account = await getAccount(connection, ata);
    return Number(account.amount) / 1e6;
  } catch {
    return 0;
  }
}

export async function getUsdcBalance(owner: PublicKey): Promise<number> {
  return getTokenBalance(owner, USDC_MINT);
}

export async function getCusdcBalance(owner: PublicKey): Promise<number> {
  const mint = getCusdcMint();
  if (!mint) return 0;
  return getTokenBalance(owner, mint);
}

export async function getSolBalance(owner: PublicKey): Promise<number> {
  const connection = getConnection();
  const lamports = await connection.getBalance(owner);
  return lamports / LAMPORTS_PER_SOL;
}

export function buildUsdcTransferInstruction(
  from: PublicKey,
  toTokenAccount: PublicKey,
  amount: number
) {
  const amountAtomic = Math.round(amount * 1e6);
  return createTransferInstruction(from, toTokenAccount, from, amountAtomic);
}

export function shortenAddress(address: string, chars = 4): string {
  return `${address.slice(0, chars)}...${address.slice(-chars)}`;
}

export function lamportsToSol(lamports: number): number {
  return lamports / LAMPORTS_PER_SOL;
}

export function solToLamports(sol: number): number {
  return Math.round(sol * LAMPORTS_PER_SOL);
}

/** Fetch the configured mainnet reserve account's USDC balance if it exists. */
export async function getMainnetVaultUsdcBalance(): Promise<number> {
  const vaultPubkey = getVaultPublicKey();
  if (!vaultPubkey) return 0;
  const connection = getMainnetConnection();
  try {
    const ata = await getAssociatedTokenAddress(
      MAINNET_USDC,
      vaultPubkey,
      true,
      TOKEN_PROGRAM_ID,
      ASSOCIATED_TOKEN_PROGRAM_ID
    );
    const account = await getAccount(connection, ata);
    const balance = Number(account.amount) / 1e6;
    return balance;
  } catch (err) {
    if (!(err instanceof TokenAccountNotFoundError)) {
      console.warn("[solana] Failed to fetch mainnet reserve USDC balance:", err);
    }
    return 0;
  }
}

// ── Earn Vault on-chain state ──────────────────────────────────────────────

export interface EarnVaultState {
  admin: PublicKey;
  usdcMint: PublicKey;
  usdtMint: PublicKey;
  cusdtMint: PublicKey;
  vaultUsdcAccount: PublicKey;
  totalUsdcBalance: number;
  totalCusdtSupply: number;
  kaminoSharesValue: number;
  kaminoApyBps: number;
  performanceFeeBps: number;
  bump: number;
  cusdtMintBump: number;
  isPaused: boolean;
  secondsSinceEpoch: number;
  exchangeRate: number;
}

const EARN_VAULT_DISCRIMINATOR = Buffer.from([251, 209, 241, 183, 47, 65, 154, 86]);

export async function getEarnVaultState(): Promise<EarnVaultState | null> {
  const connection = getEarnVaultConnection();
  try {
    const accountInfo = await connection.getAccountInfo(EARN_VAULT_STATE_PDA);
    if (!accountInfo || !accountInfo.data) {
      console.warn("[solana] Earn vault state not found");
      return null;
    }

    const data = accountInfo.data;
    let offset = 8; // skip legacy account discriminator

    const admin = new PublicKey(data.slice(offset, offset + 32));
    offset += 32;
    const usdcMint = new PublicKey(data.slice(offset, offset + 32));
    offset += 32;
    const usdtMint = new PublicKey(data.slice(offset, offset + 32));
    offset += 32;
    const cusdtMint = new PublicKey(data.slice(offset, offset + 32));
    offset += 32;
    const vaultUsdcAccount = new PublicKey(data.slice(offset, offset + 32));
    offset += 32;
    const totalUsdcBalance = Number(data.readBigUInt64LE(offset)) / 1e6;
    offset += 8;
    const totalCusdtSupply = Number(data.readBigUInt64LE(offset)) / 1e6;
    offset += 8;
    const kaminoSharesValue = Number(data.readBigUInt64LE(offset)) / 1e6;
    offset += 8;
    const kaminoApyBps = Number(data.readBigUInt64LE(offset));
    offset += 8;
    const performanceFeeBps = Number(data.readBigUInt64LE(offset));
    offset += 8;
    const bump = data[offset];
    offset += 1;
    const cusdtMintBump = data[offset];
    offset += 1;
    const isPaused = data[offset] === 1;
    offset += 1;
    const secondsSinceEpoch = Number(data.readBigUInt64LE(offset));

    const exchangeRate =
      totalCusdtSupply > 0 ? totalUsdcBalance / totalCusdtSupply : 1.0;

    return {
      admin,
      usdcMint,
      usdtMint,
      cusdtMint,
      vaultUsdcAccount,
      totalUsdcBalance,
      totalCusdtSupply,
      kaminoSharesValue,
      kaminoApyBps,
      performanceFeeBps,
      bump,
      cusdtMintBump,
      isPaused,
      secondsSinceEpoch,
      exchangeRate,
    };
  } catch (err) {
    console.warn("[solana] Failed to parse earn vault state:", err);
    return null;
  }
}
