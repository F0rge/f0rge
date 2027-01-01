#!/usr/bin/env node
// Releases one App at one commit on its Host. If that fails, puts every service it touched
// back on the image it ran before, then exits non-zero.
//   node .github/deploy/deploy.mjs --app <app> --commit <40-char sha>
// Env: Railway Apps: RAILWAY_TOKEN (project token); Pi Apps: COOLIFY_URL, COOLIFY_TOKEN.
// Optional: DEPLOY_TIMEOUT_SECONDS (per service, default 900),
//           DEPLOY_SETTLE_SECONDS (Pi: how long a container must stay up and not unhealthy, default 90).
import { parseArgs } from 'node:util';
import { pathToFileURL } from 'node:url';
import { listApps } from './deployables.mjs';
import { firstoutTransition } from './firstout-transition.mjs';

const POLL_SECONDS = 10;
const REPORT_SECONDS = 10;
const REQUEST_SECONDS = 10;
const HOST_ENV = { railway: ['RAILWAY_TOKEN'], pi: ['COOLIFY_URL', 'COOLIFY_TOKEN'] };

// Railway's deprecated count can be null. Check the current configuration
// even after removal, when no deployment snapshot may be available.
function singleReplica(deploy, legacyCount) {
  const regions = deploy?.multiRegionConfig;
  if (!regions || typeof regions !== 'object' || Array.isArray(regions)) return false;
  const entries = Object.entries(regions);
  if (entries.length !== 1) return false;
  const [[region, config]] = entries;
  return region.trim() !== '' && config?.numReplicas === 1 &&
    [legacyCount, deploy.numReplicas].every((count) => count == null || count === 1);
}

// Each Host answers the same five questions:
//   find(service) → the provider id of the service (undefined: none); throws if that is ambiguous
//   read(id) → { image } the service is configured to run now (undefined: none yet)
//   start(id, service, image, rollback, now) → a handle for the deployment it started (null: nothing to do)
//   status(id, handle) → 'pending' | 'ok' | 'failed'; called every POLL_SECONDS
//   report(id, handle, service) → what the Host says about a deployment that did not become healthy, and
//     where its logs are. This output is public: ids, statuses and stage names, never log lines or a deployment's error text.
const hosts = {
  async railway(env, fetch) {
    const gql = async (query, variables = {}, signal = AbortSignal.timeout(REQUEST_SECONDS * 1000)) => {
      const res = await fetch('https://backboard.railway.com/graphql/v2', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'project-access-token': env.RAILWAY_TOKEN },
        body: JSON.stringify({ query, variables }),
        signal: signal ?? undefined,
      });
      const body = await res.json().catch(() => ({}));
      if (!res.ok || body.errors || !body.data) {
        const unauthorised = body.errors?.length === 1 && body.errors[0].message === 'Not Authorized';
        const trace = body.errors?.[0]?.extensions?.traceId;
        const detail = /^[a-f0-9-]{8,64}$/i.test(trace ?? '') ? `; trace ${trace}` : '';
        const error = new Error(unauthorised ? `Railway: Not Authorized${detail}` : `Railway request failed (HTTP ${res.status}${detail})`);
        // A transport error, a 5xx, or a GraphQL error with uncertain effect is never
        // permission to issue another start request. Only an explicit rejection is.
        error.retryable = res.status === 429;
        const after = res.headers?.get('retry-after')?.trim() ?? '';
        error.retryAfter = /^\d+$/.test(after) ? Number(after) : Math.max(0, Math.ceil((Date.parse(after) - Date.now()) / 1000)) || 0;
        error.rejected = !body.data && (unauthorised || error.retryable || [401, 403].includes(res.status) ||
          (body.errors?.length && body.errors.every(({ extensions }) =>
            ['FORBIDDEN', 'UNAUTHENTICATED', 'GRAPHQL_PARSE_FAILED', 'GRAPHQL_VALIDATION_FAILED', 'BAD_USER_INPUT'].includes(extensions?.code))));
        throw error;
      }
      return body.data;
    };
    // A project token is bound to one project and one environment; ask it which.
    const { projectId, environmentId } = (await gql('query { projectToken { projectId environmentId } }')).projectToken;
    const { project } = await gql('query($id:String!){ project(id:$id){ services { edges { node { id name } } } } }', { id: projectId });
    const read = async (service, { inspect = false, checkReplicas = false } = {}) => {
      const fields = inspect ? 'id createdAt status deploymentStopped meta' : 'id status';
      const { serviceInstance, environment } = await gql(
        `query($service:String!,$env:String!){
          serviceInstance(serviceId:$service,environmentId:$env){
            source { image } latestDeployment { ${fields} }
            ${inspect ? `activeDeployments { ${fields} }` : ''}
            ${checkReplicas ? 'numReplicas' : ''}
          }
          ${checkReplicas ? 'environment(id:$env){ config(decryptVariables:false) }' : ''}
        }`,
        { service, env: environmentId },
      );
      return {
        image: serviceInstance.source?.image ?? undefined,
        deployment: serviceInstance.latestDeployment,
        active: serviceInstance.activeDeployments,
        singleReplica: singleReplica(environment?.config?.services?.[service]?.deploy, serviceInstance.numReplicas),
      };
    };
    const patchImage = async (id, service, image, rollback, bounded = false) => {
      const patch = {
        services: {
          [id]: {
            source: { repo: null, branch: null, commitSha: null, image, autoUpdates: { type: 'disabled' } },
            deploy: {
              preDeployCommand: service.preDeployCommand && !rollback ? [service.preDeployCommand] : [],
              startCommand: service.startCommand ?? null,
              healthcheckPath: service.healthcheckPath ?? null,
            },
          },
        },
      };
      return (await gql(
        'mutation($env:String!,$patch:EnvironmentConfig!,$message:String!){ environmentPatchCommit(environmentId:$env,patch:$patch,commitMessage:$message,skipDeploys:false) }',
        { env: environmentId, patch, message: `${rollback ? 'Roll back' : 'Release'} ${service.name} ${image.split(/[:@]/).pop().slice(0, 12)}` },
        bounded ? AbortSignal.timeout(REQUEST_SECONDS * 1000) : null,
      )).environmentPatchCommit;
    };
    const ids = new Map(project.services.edges.map(({ node }) => [node.name, node.id]));
    return {
      find: (service) => ids.get(service.name),
      read,
      inspect: (id, options) => read(id, { ...options, inspect: true }),
      async deployment(id) {
        return (await gql('query($id:String!){ deployment(id:$id){ id status } }', { id })).deployment;
      },
      async remove(id) {
        return (await gql('mutation($id:String!){ deploymentRemove(id:$id) }', { id })).deploymentRemove;
      },
      async redeploy(id) {
        return (await gql('mutation($id:String!){ deploymentRedeploy(id:$id,usePreviousImageTag:true){ id } }', { id })).deploymentRedeploy?.id;
      },
      patchImage,
      async start(id, service, image, rollback, now) {
        // An unchanged patch starts no deployment, so there would be nothing to wait for.
        if (now.image === image) {
          if (now.deployment?.status === 'SUCCESS') return null;
          throw new Error(`${service.name} is already set to ${image}, but its latest deployment is ${now.deployment?.status ?? 'missing'}; redeploy it on Railway`);
        }
        const handle = { before: now.deployment?.id, image, uncertain: true };
        try {
          handle.acknowledged = Boolean(await patchImage(id, service, image, rollback));
        } catch (error) {
          if (error.rejected) throw error;
          // A lost response can precede observable source or deployment changes.
        }
        return handle;
      },
      async status(id, handle) {
        const { deployment, image } = await read(id);
        if (!deployment || deployment.id === handle.before || image !== handle.image) return 'pending';
        if (handle.conflict || (handle.seen && handle.seen.id !== deployment.id)) {
          handle.conflict = true;
          handle.uncertain = true;
          return 'pending';
        }
        handle.seen = deployment;
        if (handle.acknowledged) handle.uncertain = false;
        if (deployment.status === 'SUCCESS') {
          handle.uncertain = false;
          return 'ok';
        }
        if (['FAILED', 'CRASHED', 'REMOVED', 'SKIPPED'].includes(deployment.status)) {
          handle.uncertain = false;
          return 'failed';
        }
        return 'pending';
      },
      async report(id, { seen }) {
        if (!seen) return 'Railway showed no new deployment';
        // `error` only tells which step failed. It is free text, so it is never printed.
        let stage;
        try {
          const { deploymentEvents } = await gql(
            'query($id:String!){ deploymentEvents(id:$id,first:100){ edges { node { step payload { error skipped } } } } }',
            { id: seen.id },
            AbortSignal.timeout(REPORT_SECONDS * 1000),
          );
          const failed = deploymentEvents.edges.filter(({ node }) => node.payload?.error && !node.payload.skipped);
          stage = failed.map(({ node }) => node.step).join(', ') || 'not reported';
        } catch (error) {
          stage = `unknown (${error.message})`;
        }
        return `Railway deployment ${seen.id} is ${seen.status}, failing stage ${stage}; read its logs with: railway logs ${seen.id} --deployment --project ${projectId} --environment ${environmentId} --service ${id}`;
      },
    };
  },

  async pi(env, fetch) {
    const api = async (path, init = {}) => {
      const res = await fetch(`${env.COOLIFY_URL.replace(/\/+$/, '')}/api/v1${path}`, {
        ...init,
        headers: { authorization: `Bearer ${env.COOLIFY_TOKEN}`, accept: 'application/json', 'content-type': 'application/json' },
      });
      // Path only: the Coolify address is not public and this log is.
      if (!res.ok) throw new Error(`Coolify: ${init.method ?? 'GET'} ${path.split('?')[0]} answered HTTP ${res.status}`);
      return res.json();
    };
    // ponytail: a fixed window. Coolify only learns a container's state about once a minute, and
    // reports "running:healthy" while a HEALTHCHECK is still in its start period, so "healthy" is
    // believed only once it has held this long. Raise it if a HEALTHCHECK takes longer to fail.
    const settle = Math.max(1, Math.ceil(Number(env.DEPLOY_SETTLE_SECONDS ?? 90) / POLL_SECONDS));
    // Only "Docker image" applications count, so an App not yet switched in Coolify is "not found".
    const applications = (await api('/applications')).filter((application) => application.build_pack === 'dockerimage');
    const before = new Map(applications.map((application) => [application.uuid, application]));
    return {
      // Fail closed: a Release must change exactly one application, and only one that runs this Project's image.
      find(service) {
        const matches = applications.filter((application) => application.name === service.name);
        if (matches.length > 1) throw new Error(`${matches.length} Docker image applications on the Pi are named ${service.name}; nothing was released`);
        if (matches[0] && matches[0].docker_registry_image_name !== service.repository)
          throw new Error(`${service.name} on the Pi runs ${matches[0].docker_registry_image_name}, not ${service.repository}; nothing was released`);
        return matches[0]?.uuid;
      },
      async read(uuid) {
        const { docker_registry_image_name: name, docker_registry_image_tag: tag } = before.get(uuid);
        return { image: tag ? `${name}:${tag}` : undefined };
      },
      async start(uuid, service, image) {
        // Coolify rejects unknown fields; the tag is all a Release changes.
        await api(`/applications/${uuid}`, { method: 'PATCH', body: JSON.stringify({ docker_registry_image_tag: image.split(':').pop() }) });
        const { deployments } = await api('/deploy', { method: 'POST', body: JSON.stringify({ uuid }) });
        const deployment = deployments?.[0]?.deployment_uuid;
        if (!deployment) throw new Error(`Coolify queued no deployment for ${service.name}: ${deployments?.[0]?.message ?? 'no reason given'}`);
        return { deployment, finished: false, good: 0, bad: 0 };
      },
      async status(uuid, handle) {
        if (!handle.finished) {
          const { status } = await api(`/deployments/${handle.deployment}`);
          handle.status = status;
          if (['failed', 'cancelled-by-user'].includes(status)) return 'failed';
          handle.finished = status === 'finished';
          return 'pending';
        }
        // "finished" only means the container was started. Its health is the application's status:
        // running:healthy | running:unknown (no HEALTHCHECK) | running:unhealthy | exited |
        // restarting:… | degraded:… | starting:…
        const { status = '' } = await api(`/applications/${uuid}`);
        handle.container = status;
        handle.good = ['running:healthy', 'running:unknown'].includes(status) ? handle.good + 1 : 0;
        handle.bad = /^(exited|restarting|degraded)|unhealthy/.test(status) ? handle.bad + 1 : 0;
        if (handle.bad >= 2) return 'failed'; // twice: one read can still describe the old container
        return handle.good >= settle ? 'ok' : 'pending';
      },
      // Coolify has no failing stage or reason outside the log itself, and its address is not public.
      async report(uuid, { deployment, status = 'in an unknown state', container }, service) {
        return `Coolify deployment ${deployment} is ${status}${container ? `, container ${container}` : ''}; read its logs in Coolify, application ${service.name}`;
      },
    };
  },
};

export async function deploy({
  app,
  commit,
  recoverFrom = '',
  inspectImage,
  revision,
  root = process.cwd(),
  env = process.env,
  fetch = globalThis.fetch,
  sleep = (seconds) => new Promise((resolve) => setTimeout(resolve, seconds * 1000)),
  log = console.log,
}) {
  if (!/^[0-9a-f]{40}$/.test(commit ?? '')) throw new Error('--commit must be a full 40-character commit sha');
  const entry = listApps(root).find((candidate) => candidate.app === app);
  if (!entry) throw new Error(`"${app}" is not a deployable App (no Project with scope:${app} has a deploy block)`);

  if (recoverFrom && (app !== 'firstout' || !/^[0-9a-f]{40}$/.test(recoverFrom) ||
      env.GITHUB_REF !== 'refs/heads/main' || env.GITHUB_EVENT_NAME !== 'workflow_dispatch'))
    throw new Error('Firstout Python recovery requires a main workflow dispatch and a full running Rust commit SHA');

  // Fail closed: everything below this block is checked before anything changes on the Host.
  const unset = HOST_ENV[entry.host].filter((name) => !env[name]);
  if (app === 'firstout' && unset.includes('RAILWAY_TOKEN'))
    throw new Error('The firstout GitHub environment requires the FIRSTOUT_RAILWAY_TOKEN secret. Nothing was released.');
  if (unset.length) throw new Error(`${unset.join(', ')} not set for App ${app}; nothing was released`);
  const services = entry.projects
    .flatMap((project) => project.services.map((service) => ({ ...service, repository: project.image, image: `${project.image}:${commit}` })))
    .sort((a, b) => Boolean(b.preDeployCommand) - Boolean(a.preDeployCommand)); // migrations first
  if (services.some((service) => service.stopFirst))
    throw new Error('stopFirst was retired because Railway Stop cannot prove a writer has exited; nothing was released');
  // Firstout always needs the writer fence, even if a configuration edit drops the generation.
  const transitions = services.filter((service) => Object.hasOwn(service, 'runtimeTransition'));
  if (app === 'firstout') {
    const [api] = transitions;
    if (entry.host !== 'railway' || transitions.length !== 1 || api.name !== 'firstout-api' ||
        !Number.isSafeInteger(api.runtimeTransition) || api.runtimeTransition < 1)
      throw new Error('Firstout requires a positive integer runtimeTransition on the Railway API only');
  } else if (transitions.length) {
    throw new Error('Runtime transition is supported only for Firstout on Railway');
  }
  const unsupported = services.filter((service) => entry.host === 'pi' && (service.preDeployCommand || service.startCommand));
  if (unsupported.length)
    throw new Error(`preDeployCommand/startCommand are not sent to the Pi (${unsupported.map((service) => service.name).join(', ')}); nothing was released`);
  const host = await hosts[entry.host](env, fetch);
  const ids = new Map(services.map((service) => [service.name, host.find(service)]));
  const missing = services.filter((service) => !ids.get(service.name));
  if (missing.length)
    throw new Error(`${missing.map((service) => service.name).join(', ')} not found on ${entry.host} for App ${app}; nothing was released`);

  const timeout = Math.min(900, Math.max(10, Number(env.DEPLOY_TIMEOUT_SECONDS) || 900));
  if (app === 'firstout') {
    return firstoutTransition({ commit, recoverFrom, root, env, host, ids, services, fetch, sleep, log, timeout, inspectImage, revision });
  }
  const touched = []; // { service, previous }: what to put back, recorded before each change
  const unhealthy = []; // { service, handle }: what to ask the Host about once everything is put back
  const release = async (service, image, rollback = false) => {
    const id = ids.get(service.name);
    const now = await host.read(id);
    const touch = { service, previous: now.image };
    if (!rollback) touched.push(touch);
    const handle = await host.start(id, service, image, rollback, now);
    touch.handle = handle;
    if (!handle) return log(`${service.name}: already running ${image}`);
    log(`${service.name}: ${rollback ? 'putting back' : 'releasing'} ${image}`);
    unhealthy.push({ service, handle });
    const deadline = Date.now() + timeout * 1000;
    for (let waited = 0; waited < timeout && Date.now() < deadline; waited += POLL_SECONDS) {
      await sleep(POLL_SECONDS);
      const status = await host.status(id, handle).catch(() => 'pending'); // one bad poll is not a failed Release
      if (status === 'ok') {
        unhealthy.pop();
        return log(`${service.name}: healthy`);
      }
      if (status === 'failed') throw new Error(`${service.name} failed to become healthy on ${image}`);
    }
    if (handle.uncertain) throw new Error(`${service.name} has an unresolved Railway request for ${image}`);
    throw new Error(`${service.name} was not healthy within ${timeout}s on ${image}`);
  };

  try {
    for (const service of services) await release(service, service.image);
    log(`Released ${app} at ${commit}`);
  } catch (error) {
    log(`Release of ${app} failed: ${error.message}`);
    let incomplete = false;
    for (const { service, previous, handle } of touched.reverse()) {
      if (handle?.uncertain) {
        incomplete = true;
        log(`${service.name}: recovery incomplete; reconcile the unresolved Railway request before another start`);
        continue;
      }
      if (!previous || previous === service.image) {
        log(`${service.name}: ran no other image before this Release; left as it is`);
        continue;
      }
      await release(service, previous, true).catch((rollbackError) => {
        if (rollbackError.message.includes('unresolved Railway request')) incomplete = true;
        log(`${service.name}: rollback failed: ${rollbackError.message}`);
      });
    }
    // Last and best-effort: nothing here can hold up a rollback or change the outcome.
    for (const { service, handle } of unhealthy) {
      const report = await host.report(ids.get(service.name), handle, service).catch((reportError) => `no report from the Host: ${reportError.message}`);
      log(`${service.name}: ${report}`);
    }
    throw new Error(`Release of ${app} at ${commit} failed${incomplete ? '; recovery incomplete' : ''}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { values } = parseArgs({ options: { app: { type: 'string' }, commit: { type: 'string' }, 'recover-from': { type: 'string' } } });
  deploy({ app: values.app, commit: values.commit, recoverFrom: values['recover-from'] }).catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
