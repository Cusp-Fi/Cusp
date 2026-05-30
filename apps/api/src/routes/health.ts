import { Router, type Request, type Response } from "express";
import { HEALTHCHECK_STRICT_DB } from "../config/index.js";
import { checkRailwayHealth } from "../db/railway.js";

const router = Router();

async function healthHandler(_req: Request, res: Response) {
  const db = await checkRailwayHealth();
  const dbHealthy = db.ok || (!HEALTHCHECK_STRICT_DB && db.state !== "reachable");

  const status = dbHealthy
    ? db.ok
      ? "ok"
      : "degraded"
    : "unhealthy";

  res.status(status === "unhealthy" ? 503 : 200).json({
    status,
    timestamp: new Date().toISOString(),
    db: db.state,
    ...(db.error ? { dbError: db.error } : {}),
    strictDb: HEALTHCHECK_STRICT_DB,
    services: {
      dflow: !!process.env.DFLOW_API_KEY,
      supabase: !!process.env.SUPABASE_URL,
      railway_postgres: !!process.env.DATABASE_URL,
      solana: !!process.env.SOLANA_RPC_URL,
    },
  });
}

router.get("/health", healthHandler);
router.get("/api/health", healthHandler);

export default router;
