import { createContext, useContext } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { ApiClient } from './client'
import { httpClient } from './http'
import type { SettingsPatch } from '../types/settings'
import type { NoteTarget } from '../types/library'
import { setModelTimeoutSec } from '../lib/timeouts'

export const ClientContext = createContext<ApiClient>(httpClient())
export const useClient = () => useContext(ClientContext)

export function useTodayIssue(opts?: { refetchInterval?: number | false }) {
  const client = useClient()
  return useQuery({ queryKey: ['issue', 'today'], queryFn: () => client.getTodayIssue(),
    refetchInterval: opts?.refetchInterval ?? false, retry: false })
}
const expandKey = (t: NoteTarget | null) => ['note-expand', t ? (t.id ?? `title:${t.title}`) : null]

/** The long summary of one note — by id (Library) or title (editions). The
 * engine saves it, so reopening is instant; cached here for the session too. */
export function useExpandNote(target: NoteTarget | null) {
  const client = useClient()
  return useQuery({ queryKey: expandKey(target),
    queryFn: () => (target!.id ? client.expandNoteById(target!.id) : client.expandNote(target!.title)),
    enabled: !!target, staleTime: Infinity, retry: false })
}
export function useRegenerateNote(target: NoteTarget | null) {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: () => (target!.id ? client.expandNoteById(target!.id, true) : client.expandNote(target!.title, true)),
    onSuccess: (data) => {
      queryClient.setQueryData(expandKey(target), data)
      queryClient.invalidateQueries({ queryKey: ['library'] })
    },
  })
}
export function useLibrary() {
  const client = useClient()
  return useQuery({ queryKey: ['library'], queryFn: () => client.listNotes() })
}
export function useReview(issueId: string | undefined) {
  const client = useClient()
  return useQuery({ queryKey: ['review', issueId], queryFn: () => client.getReview(issueId!), enabled: !!issueId, retry: false })
}
export function useSaveReview(issueId: string) {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (review: import('../types/review').ReviewIn) => client.saveReview(issueId, review),
    onSuccess: (data) => {
      queryClient.setQueryData(['review', issueId], data)
      queryClient.invalidateQueries({ queryKey: ['archive'] })
    },
  })
}
export function useGraph() {
  const client = useClient()
  return useQuery({ queryKey: ['graph'], queryFn: () => client.getGraph() })
}
export function useNote(id: string | undefined) {
  const client = useClient()
  return useQuery({ queryKey: ['note', id], queryFn: () => client.getNote(id!), enabled: !!id, retry: false })
}
export function useIssue(id: string | undefined, opts?: { enabled?: boolean }) {
  const client = useClient()
  return useQuery({ queryKey: ['issue', id], queryFn: () => client.getIssue(id!),
    enabled: (opts?.enabled ?? true) && !!id, retry: false })
}
export function useArchive() {
  const client = useClient()
  return useQuery({ queryKey: ['archive'], queryFn: () => client.getArchive() })
}
export function useSettings() {
  const client = useClient()
  // retry:false — on a fresh install the engine is often unreachable (no URL
  // set yet); retrying 3× with backoff just stalls the "Loading…" gate for
  // seconds before onboarding can appear. Fail fast and show onboarding.
  return useQuery({ queryKey: ['settings'], retry: false, queryFn: async () => {
    const s = await client.getSettings()
    setModelTimeoutSec(s.model_timeout_seconds)   // AI requests wait a bit longer than the engine
    return s
  } })
}
export function useSaveSettings() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (patch: SettingsPatch) => client.saveSettings(patch),
    onSuccess: (data) => {
      setModelTimeoutSec(data.model_timeout_seconds)
      queryClient.setQueryData(['settings'], data)
      queryClient.invalidateQueries({ queryKey: ['status'] })   // delivery/cadence/timezone move next_edition_at
    },
  })
}
export function usePromptDefaults() {
  const client = useClient()
  return useQuery({ queryKey: ['prompt-defaults'], queryFn: () => client.getPromptDefaults(),
    staleTime: Infinity, retry: false })
}
export function useStatus(opts?: { refetchInterval?: number | false }) {
  const client = useClient()
  return useQuery({ queryKey: ['status'], queryFn: () => client.getStatus(),
    refetchInterval: opts?.refetchInterval ?? false })
}
export function useReindex() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({ mutationFn: (force?: boolean) => client.reindex(force),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['status'] }) })
}
export function useTriggerIssue() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({ mutationFn: () => client.triggerIssue(),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['status'] }) })
}
export function useCancelJobs() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({ mutationFn: (type: string) => client.cancelJobs(type),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['status'] }) })
}
export function useSetIssueFlags() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ id, patch }: { id: string; patch: { active?: boolean; favorite?: boolean } }) =>
      client.setIssueFlags(id, patch),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['archive'] }),
  })
}
