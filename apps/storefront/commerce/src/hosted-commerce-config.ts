import { isHostedRuntime } from './runtime-safety'

type Environment = Record<string, string | undefined>

const cutoverRedisVariable = 'STOREFRONT_MEDUSA_223_REDIS_URL'

export class HostedCommerceConfigError extends Error {}

function redisEndpoint(value: string | undefined, variable: string): string {
  const invalid = new HostedCommerceConfigError(`Hosted DasKasas requires a plain Redis URL for ${variable}`)
  try {
    const url = new URL(value ?? '')
    const database = url.pathname.slice(1)
    if (!['redis:', 'rediss:'].includes(url.protocol) || !url.hostname ||
        url.search || url.hash || !/^\d*$/.test(database) || !Number.isSafeInteger(Number(database))) {
      throw invalid
    }
    // Both Redis clients decode userinfo before connecting.
    decodeURIComponent(url.username)
    decodeURIComponent(url.password)
    // Redis URLs have opaque hosts in the URL parser. Canonicalize aliases
    // such as casing, trailing dots, and percent-encoded host characters.
    const host = new URL(`http://${url.hostname}`).hostname.replace(/\.$/, '')
    return `${host}:${url.port || '6379'}`
  } catch {
    throw invalid
  }
}

/** Validate hosted configuration and return the Redis URL for this Medusa image. */
export function assertHostedCommerceConfig(env: Environment): string | undefined {
  if (!isHostedRuntime(env)) return env.REDIS_URL

  const required = ['DATABASE_URL', 'REDIS_URL', cutoverRedisVariable]
  const missing = required.filter((name) => !env[name]?.trim())
  if (missing.length) {
    throw new HostedCommerceConfigError(`Hosted DasKasas requires ${missing.join(', ')}`)
  }

  const weakSecrets = ['JWT_SECRET', 'COOKIE_SECRET', 'STOREFRONT_BFF_SECRET']
    .filter((name) => (env[name]?.trim().length ?? 0) < 32)
  if (weakSecrets.length) {
    throw new HostedCommerceConfigError(`Hosted DasKasas requires at least 32 characters for ${weakSecrets.join(', ')}`)
  }

  // The image restored by the generic release rollback still uses REDIS_URL.
  // BullMQ 5 and 6 cannot share the same Redis after scheduler migration.
  const legacyUrl = env.REDIS_URL?.trim()
  const candidateUrl = env[cutoverRedisVariable]?.trim()
  if (redisEndpoint(legacyUrl, 'REDIS_URL') === redisEndpoint(candidateUrl, cutoverRedisVariable)) {
    throw new HostedCommerceConfigError(`Hosted DasKasas requires ${cutoverRedisVariable} on a different Redis host or port from REDIS_URL`)
  }
  return candidateUrl
}
