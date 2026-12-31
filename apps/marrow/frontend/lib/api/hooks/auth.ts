'use client'

import { type QueryClient, useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import { apiGetRaw, apiPost, ApiError, configureApi, apiRequestHeaders } from '@f0rge/ui/api'
import type { AuthUser, LoginCredentials, SignupCredentials } from '../types'

export const SESSION_CHANGE = 'marrow.session.change'

// Notify other open tabs without storing any identity, cookie or journal data.
function announceSessionChange() {
  try {
    localStorage.setItem(SESSION_CHANGE, String(Date.now()))
  } catch {
    // The API also checks the submitting tab's account if storage is unavailable.
  }
}

const UNAUTHENTICATED: AuthUser = { authenticated: false }

// The account precondition must not change under a mounted editor, including
// a reconnect after a tab missed the storage notification.
export function bindAccount(client: QueryClient, account: string | null) {
  const previous = apiRequestHeaders()['X-Marrow-Account']
  if (previous && previous !== account) {
    client.clear()
    window.location.reload()
    return false
  }
  configureApi({ requestHeaders: account ? { 'X-Marrow-Account': account } : {} })
  return true
}

export function useAuth() {
  const client = useQueryClient()
  return useQuery<AuthUser>({
    queryKey: ['auth'],
    queryFn: async ({ signal }) => {
      try {
        const response = await apiGetRaw('/auth/me')
        const auth: AuthUser = await response.json()
        const account = response.headers.get('X-Marrow-Account')
        if (signal.aborted) return UNAUTHENTICATED
        if (!bindAccount(client, account)) return UNAUTHENTICATED
        return auth
      } catch (err) {
        // 401 is the normal logged-out state — don't leave stale authenticated:true
        // in cache (react-query keeps previous data on error) or SessionGuard loops.
        if (err instanceof ApiError && err.status === 401) {
          return UNAUTHENTICATED
        }
        throw err
      }
    },
    retry: false,
  })
}

export function useLogin() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (credentials: LoginCredentials) => apiPost('/auth/login', credentials),
    onSuccess: () => {
      queryClient.clear()
      announceSessionChange()
    },
  })
}

export function useSignup() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (credentials: SignupCredentials) => apiPost('/auth/signup', credentials),
    onSuccess: () => {
      queryClient.clear()
      announceSessionChange()
    },
  })
}

export function useLogout() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: () => apiPost('/auth/logout', {}),
    onSuccess: () => {
      queryClient.clear()
      announceSessionChange()
    },
  })
}
