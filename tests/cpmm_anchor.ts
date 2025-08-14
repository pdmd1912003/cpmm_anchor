import * as anchor from "@coral-xyz/anchor";
import {
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
  createAssociatedTokenAccountInstruction,
  createInitializeMintInstruction,
  createMintToInstruction,
  getAssociatedTokenAddress,
} from "@solana/spl-token";
import { PublicKey, SystemProgram, Keypair, LAMPORTS_PER_SOL } from "@solana/web3.js";
import { expect } from "chai";

describe("cpmm_anchor full flow", () => {
  // Anchor provider
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);
  const connection = provider.connection;

  const program = anchor.workspace.CpmmAnchor;

  // Constants
  const WSOL_MINT = new PublicKey("So11111111111111111111111111111111111111112");
  const CUSTOM_MINT = new PublicKey("Gob5xU7oxSn5BzrbNstehsfz5osfeeco4kSnE34Hj8D6");

  // Users
  const user = provider.wallet;
  let userTokenA: PublicKey;
  let userTokenB: PublicKey;
  let userLpToken: PublicKey;

  // Pool accounts
  let poolPda: PublicKey;
  let poolBump: number;
  let lpMint: Keypair;
  let vaultA: Keypair;
  let vaultB: Keypair;

  it("Airdrop SOL for test", async () => {
    const sig = await connection.requestAirdrop(user.publicKey, 2 * LAMPORTS_PER_SOL);
    await connection.confirmTransaction(sig);
  });

  it("Create ATA for WSOL and custom token", async () => {
    userTokenA = await getAssociatedTokenAddress(WSOL_MINT, user.publicKey);
    userTokenB = await getAssociatedTokenAddress(CUSTOM_MINT, user.publicKey);

    const tx = new anchor.web3.Transaction();
    tx.add(
      createAssociatedTokenAccountInstruction(
        user.publicKey,
        userTokenA,
        user.publicKey,
        WSOL_MINT,
        TOKEN_PROGRAM_ID,
        ASSOCIATED_TOKEN_PROGRAM_ID
      ),
      createAssociatedTokenAccountInstruction(
        user.publicKey,
        userTokenB,
        user.publicKey,
        CUSTOM_MINT,
        TOKEN_PROGRAM_ID,
        ASSOCIATED_TOKEN_PROGRAM_ID
      )
    );
    await provider.sendAndConfirm(tx);

    console.log("User Token A ATA:", userTokenA.toBase58());
    console.log("User Token B ATA:", userTokenB.toBase58());
  });

  it("Mint custom token to user", async () => {
    console.log("Please ensure custom token is minted to user ATA before running tests.");
  });

  it("Create Pool", async () => {
    [poolPda, poolBump] = PublicKey.findProgramAddressSync(
      [Buffer.from("pool"), WSOL_MINT.toBuffer(), CUSTOM_MINT.toBuffer()],
      program.programId
    );

    lpMint = Keypair.generate();
    vaultA = Keypair.generate();
    vaultB = Keypair.generate();

    userLpToken = await getAssociatedTokenAddress(lpMint.publicKey, user.publicKey);

    const tx = await program.methods
      .createPool(
        new anchor.BN(1_000_000_000),
        new anchor.BN(2_000_000_000), // mint_b_amount
        2500,
        120000 
      )
      .accounts({
        pool: poolPda,
        mintA: WSOL_MINT,
        mintB: CUSTOM_MINT,
        lpMint: lpMint.publicKey,
        vaultA: vaultA.publicKey,
        vaultB: vaultB.publicKey,
        userTokenA: userTokenA,
        userTokenB: userTokenB,
        userLpToken: userLpToken,
        user: user.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .signers([lpMint, vaultA, vaultB])
      .rpc();

    console.log("Create pool tx:", tx);
  });

  it("Add Liquidity", async () => {
    const tx = await program.methods
      .addLiquidity(
        new anchor.BN(500_000_000), // amount_a
        new anchor.BN(1_000_000_000) // amount_b
      )
      .accounts({
        pool: poolPda,
        vaultA: vaultA.publicKey,
        vaultB: vaultB.publicKey,
        userTokenA: userTokenA,
        userTokenB: userTokenB,
        userLpToken: userLpToken,
        lpMint: lpMint.publicKey,
        user: user.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
      })
      .rpc();

    console.log("Add liquidity tx:", tx);
  });

  it("Swap WSOL -> Custom Token", async () => {
    const tx = await program.methods
      .swap(
        new anchor.BN(100_000_000), // amount_in
        new anchor.BN(1), // min_amount_out
        true // is_a_to_b
      )
      .accounts({
        pool: poolPda,
        vaultIn: vaultA.publicKey,
        vaultOut: vaultB.publicKey,
        userTokenIn: userTokenA,
        userTokenOut: userTokenB,
        user: user.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
      })
      .rpc();

    console.log("Swap tx:", tx);
  });
});
