import {
  DragDropProvider,
  KeyboardSensor,
  PointerSensor,
  type DragEndEvent,
} from '@dnd-kit/react'
import { isSortable } from '@dnd-kit/react/sortable'
import {
  CheckBoxOutlineBlankRounded,
  CheckBoxRounded,
  ClearRounded,
  ContentPasteRounded,
  DeleteRounded,
  IndeterminateCheckBoxRounded,
  LocalFireDepartmentRounded,
  RefreshRounded,
  TextSnippetOutlined,
  TuneRounded,
} from '@mui/icons-material'
import {
  Box,
  Button,
  Divider,
  Grid,
  IconButton,
  Stack,
  Typography,
} from '@mui/material'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { readText } from '@tauri-apps/plugin-clipboard-manager'
import { readTextFile } from '@tauri-apps/plugin-fs'
import { useLockFn } from 'ahooks'
import { throttle } from 'lodash-es'
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react'
import { useTranslation } from 'react-i18next'

import {
  BaseDialog,
  BasePage,
  BaseStyledTextField,
  type DialogRef,
} from '@/components/base'
import {
  ProfileInspector,
  type ProfileItemAction,
} from '@/components/profile/profile-inspector'
import { ProfileItem } from '@/components/profile/profile-item'
import { ProfileMore } from '@/components/profile/profile-more'
import {
  ProfileViewer,
  type ProfileViewerRef,
} from '@/components/profile/profile-viewer'
import { ConfigViewer } from '@/components/setting/mods/config-viewer'
import { useProfiles } from '@/hooks/use-profiles'
import {
  createProfile,
  deleteProfile,
  enhanceProfiles,
  getRuntimeLogs,
  importProfile,
  reorderProfile,
  updateProfile,
} from '@/services/cmds'
import { mutate } from '@/services/mutate'
import { errorDetail, showNotice } from '@/services/notice-service'
import {
  fetchProfilesIntoCache,
  getProfileSwitch,
  selectProfile,
  subscribeProfileSwitch,
} from '@/services/profiles'
import { revalidateQuery, useQuery } from '@/services/query-client'
import { useThemeMode } from '@/services/states'
import {
  useProfileLoadingCache,
  useProfileUpdates,
  useSetProfileLoading,
} from '@/store/app-store-context'
import { ConsoleBadge, ConsoleMasterDetail } from '@/ui/console'
import { debugLog } from '@/utils/debug'
import { isValidUrl } from '@/utils/network'

// 与 src-tauri/src/main.rs 的 worker_limit 上限(8)保持一致，避免前后端更新风暴不对齐
const PROFILE_UPDATE_WORKER_LIMIT = 8
const profilePointerSensor = PointerSensor.configure({
  activationConstraints: () => undefined,
})

const ProfilePage = () => {
  const { t } = useTranslation()
  const [url, setUrl] = useState('')
  const [profileDndRevision, setProfileDndRevision] = useState(0)
  const [activatings, setActivatings] = useState<string[]>([])
  const profileSwitch = useSyncExternalStore(
    subscribeProfileSwitch,
    getProfileSwitch,
  )
  const [loading, setLoading] = useState(false)

  const [batchMode, setBatchMode] = useState(false)
  const [selectedProfiles, setSelectedProfiles] = useState<Set<string>>(
    () => new Set(),
  )
  const [batchDeleteConfirmOpen, setBatchDeleteConfirmOpen] = useState(false)
  const [inspectedUid, setInspectedUid] = useState<string | null>(null)
  const [inspectorOpen, setInspectorOpen] = useState(false)
  const itemActionsMapRef = useRef<
    Map<string, (action: ProfileItemAction) => void>
  >(new Map())

  const registerItemActions = useCallback(
    (uid: string, handler: ((action: ProfileItemAction) => void) | null) => {
      if (handler) {
        itemActionsMapRef.current.set(uid, handler)
      } else {
        itemActionsMapRef.current.delete(uid)
      }
    },
    [],
  )

  const dispatchItemAction = useCallback(
    (uid: string, action: ProfileItemAction) => {
      itemActionsMapRef.current.get(uid)?.(action)
    },
    [],
  )

  const handleInspectProfile = useCallback((uid: string) => {
    setInspectedUid(uid)
    setInspectorOpen(true)
  }, [])

  const { profiles = {}, mutateProfiles, error, isStale } = useProfiles()

  useEffect(() => {
    const unlisten = getCurrentWindow().onDragDropEvent(async (event) => {
      if (event.payload.type !== 'drop') return
      const paths = event.payload.paths

      for (const file of paths) {
        if (!file.endsWith('.yaml') && !file.endsWith('.yml')) {
          showNotice.error('profiles.page.feedback.errors.onlyYaml')
          continue
        }
        const item = {
          type: 'local',
          name: file.split(/\/|\\/).pop() ?? 'New Profile',
          desc: '',
          url: '',
          option: {
            with_proxy: false,
            self_proxy: false,
          },
        } as IProfileItem
        const data = await readTextFile(file)
        await mutate(() => createProfile(item, data), {
          id: 'create-profile',
          errorNotice: false,
          revalidate: [['getProfiles']],
        })
      }
      await mutate(() => enhanceProfiles(), {
        id: 'enhance-profiles',
        errorNotice: false,
      })
    })

    return () => {
      void unlisten.then((cleanup) => cleanup())
    }
  }, [])

  const onEmergencyRefresh = useLockFn(async () => {
    debugLog('[紧急刷新] 开始强制刷新所有数据')

    try {
      await Promise.all([revalidateQuery(['getRuntimeLogs']), mutateProfiles()])

      await new Promise((resolve) => setTimeout(resolve, 500))
      await onEnhance(false)

      showNotice.success(
        'profiles.page.feedback.notices.forceRefreshCompleted',
        2000,
      )
    } catch (error) {
      console.error('[紧急刷新] 失败:', error)
      showNotice.error(
        'profiles.page.feedback.notices.emergencyRefreshFailed',
        { message: errorDetail(error) },
        4000,
      )
    }
  })

  const { data: chainLogs = {}, refetch: refetchLogs } = useQuery({
    queryKey: ['getRuntimeLogs'],
    queryFn: getRuntimeLogs,
  })
  const refetchLogsRef = useRef(refetchLogs)
  refetchLogsRef.current = refetchLogs
  const mutateLogs = useCallback(() => refetchLogsRef.current(), [])

  const viewerRef = useRef<ProfileViewerRef>(null)
  const configRef = useRef<DialogRef>(null)

  const profileItems = useMemo(() => {
    const items = profiles.items || []

    const type1 = ['local', 'remote']

    return items.filter((i) => i?.type && type1.includes(i.type))
  }, [profiles])

  const currentActivatings = () => {
    return [...new Set([profiles.current ?? ''])].filter(Boolean)
  }

  const onImport = async () => {
    if (!url) return
    if (!isValidUrl(url)) {
      showNotice.error('profiles.page.feedback.errors.invalidUrl')
      return
    }
    setLoading(true)

    const prevCurrent = profiles.current

    const handleImportSuccess = async (noticeKey: string) => {
      showNotice.success(noticeKey)
      setUrl('')
      await performRobustRefresh(prevCurrent)
    }
    try {
      await mutate(() => importProfile(url), {
        id: 'import-profile',
        errorNotice: false,
      })
      await handleImportSuccess('shared.feedback.notifications.importSuccess')
    } catch (initialErr) {
      console.warn('[订阅导入] 首次导入失败:', initialErr)

      const initialDetail = errorDetail(initialErr)
      if (initialDetail.toLowerCase().includes('legacy tls')) {
        showNotice.error(initialErr)
        return
      }

      showNotice.info('profiles.page.feedback.notifications.importRetry')
      try {
        await mutate(
          () =>
            importProfile(url, {
              with_proxy: false,
              self_proxy: true,
            }),
          {
            id: 'import-profile',
            errorNotice: false,
          },
        )
        await handleImportSuccess(
          'shared.feedback.notifications.importWithClashProxy',
        )
      } catch (retryErr) {
        showNotice.error(
          'profiles.page.feedback.notifications.importFail',
          retryErr,
        )
      }
    } finally {
      setLoading(false)
    }
  }

  // `useProfiles` already retries three times; add only one business-level retry.
  const performRobustRefresh = async (prevCurrent?: string | null) => {
    let retryCount = 0
    const maxRetries = 1
    const baseDelay = 200

    while (retryCount < maxRetries) {
      try {
        debugLog(`[导入刷新] 第${retryCount + 1}次尝试刷新配置数据`)

        const fresh = await fetchProfilesIntoCache()

        await new Promise((resolve) =>
          setTimeout(resolve, baseDelay * (retryCount + 1)),
        )

        if (fresh?.current !== prevCurrent) {
          await onEnhance(false)
        }
        return
      } catch (error) {
        console.error(`[导入刷新] 第${retryCount + 1}次刷新失败:`, error)
        retryCount++
        await new Promise((resolve) =>
          setTimeout(resolve, baseDelay * retryCount),
        )
      }
    }

    console.warn(`[导入刷新] 常规刷新失败，尝试清除缓存重新获取`)
    try {
      const fresh = await fetchProfilesIntoCache()
      if (fresh?.current !== prevCurrent) {
        await onEnhance(false)
      }
      showNotice.error(
        'profiles.page.feedback.notifications.importNeedsRefresh',
        3000,
      )
    } catch (finalError) {
      console.error(`[导入刷新] 最终刷新尝试失败:`, finalError)
      showNotice.error(
        'profiles.page.feedback.notifications.importSuccess',
        5000,
      )
    }
  }

  const onDragEnd = async (event: DragEndEvent) => {
    const { operation, canceled } = event
    const { source, target } = operation
    if (canceled || !target || !isSortable(source)) return

    const { index: newIndex, initialIndex: oldIndex } = source.sortable
    if (
      oldIndex < 0 ||
      newIndex < 0 ||
      oldIndex >= profileItems.length ||
      newIndex >= profileItems.length ||
      oldIndex === newIndex
    ) {
      return
    }

    const activeId = profileItems[oldIndex]?.uid
    const overId = profileItems[newIndex]?.uid
    if (activeId == null || overId == null || activeId === overId) return

    try {
      await mutate(() => reorderProfile(activeId, overId), {
        id: 'reorder-profile',
        errorNotice: false,
      })
      mutateProfiles()
    } catch (error) {
      setProfileDndRevision((revision) => revision + 1)
      showNotice.error(error)
    }
  }

  const activeProfileUid = profiles.current
  const onSelect = useCallback(
    (profile: string, force: boolean) => {
      selectProfile(profile, force, activeProfileUid)
    },
    [activeProfileUid],
  )

  const onEnhance = useLockFn(async (notifySuccess: boolean) => {
    if (getProfileSwitch()) {
      debugLog(
        `[Profile] 有profile正在切换中(${getProfileSwitch()?.profile})，跳过enhance操作`,
      )
      return
    }

    const currentProfiles = currentActivatings()
    setActivatings((prev) => [...new Set([...prev, ...currentProfiles])])

    try {
      const result = await mutate(() => enhanceProfiles(), {
        id: 'enhance-profiles',
        errorNotice: false,
      })
      if (!(result.ok && result.value === true)) return
      mutateLogs()
      if (notifySuccess) {
        showNotice.success(
          'profiles.page.feedback.notifications.profileReactivated',
          1000,
        )
      }
    } catch (err: any) {
      showNotice.error(err, 3000)
    } finally {
      setActivatings([])
    }
  })

  const onDelete = useLockFn(async (uid: string) => {
    const current = profiles.current === uid
    try {
      setActivatings([...(current ? currentActivatings() : []), uid])
      await mutate(() => deleteProfile(uid), {
        id: 'delete-profile',
        errorNotice: false,
      })
      mutateProfiles()
      mutateLogs()
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setActivatings([])
    }
  })

  const loadingCache = useProfileLoadingCache()
  const { updateRevisions: completedUpdateRevisions, timerRevisions } =
    useProfileUpdates()
  const setLoadingProfiles = useSetProfileLoading()

  const runProfileUpdates = useCallback(
    async (uids: string[]) => {
      if (uids.length === 0) return

      const throttleMutate = throttle(mutateProfiles, 2000, {
        trailing: true,
      })
      let cursor = 0

      const updateOne = async (uid: string) => {
        try {
          // Per-uid id: the worker pool must not dedupe distinct subscriptions.
          await mutate(() => updateProfile(uid), {
            id: `update-profile:${uid}`,
            errorNotice: false,
          })
          throttleMutate()
        } catch (err: any) {
          console.error(`更新订阅 ${uid} 失败:`, err)
        }
      }

      const worker = async () => {
        while (cursor < uids.length) {
          const uid = uids[cursor++]
          await updateOne(uid)
        }
      }

      try {
        const active = Math.min(PROFILE_UPDATE_WORKER_LIMIT, uids.length)
        await Promise.allSettled(Array.from({ length: active }, worker))
      } finally {
        setLoadingProfiles(uids, false)
        void mutateProfiles()
      }
    },
    [mutateProfiles, setLoadingProfiles],
  )
  const onUpdateAll = useLockFn(async () => {
    const items = profileItems.filter((e) => e.type === 'remote')
    const target = items
      .map((item) => item.uid!)
      .filter((uid) => !loadingCache.has(uid))

    setLoadingProfiles(target, true)
    await runProfileUpdates(target)
  })

  const onCopyLink = async () => {
    const text = await readText()
    if (text) setUrl(text)
  }

  const toggleBatchMode = () => {
    setBatchMode(!batchMode)
    if (!batchMode) {
      setSelectedProfiles(new Set())
    }
  }

  const toggleProfileSelection = useCallback((uid: string) => {
    setSelectedProfiles((prev) => {
      const newSet = new Set(prev)
      if (newSet.has(uid)) {
        newSet.delete(uid)
      } else {
        newSet.add(uid)
      }
      return newSet
    })
  }, [])

  // Item-grid callbacks stay identity-stable so ProfileItem's memo holds
  // across unrelated page state (URL input keystrokes, switch spinners).
  // onEnhance/onDelete are useLockFn wrappers whose identity changes every
  // render, so they are read through refs here.
  const onEnhanceRef = useRef(onEnhance)
  onEnhanceRef.current = onEnhance
  const onDeleteRef = useRef(onDelete)
  onDeleteRef.current = onDelete

  const handleItemEdit = useCallback((item: IProfileItem) => {
    viewerRef.current?.edit(item)
  }, [])

  const handleItemSave = useCallback(
    async (uid: string, prev?: string, curr?: string) => {
      if (prev !== curr && profiles.current === uid) {
        await onEnhanceRef.current(false)
      }
    },
    [profiles],
  )

  const handleItemDelete = useCallback(
    (uid: string) => {
      if (batchMode) {
        toggleProfileSelection(uid)
      } else {
        onDeleteRef.current(uid)
      }
    },
    [batchMode, toggleProfileSelection],
  )

  const selectAllProfiles = () => {
    setSelectedProfiles(new Set(profileItems.map((item) => item.uid!)))
  }

  const clearAllSelections = () => {
    setSelectedProfiles(new Set())
  }

  const isAllSelected = () => {
    return (
      profileItems.length > 0 && profileItems.length === selectedProfiles.size
    )
  }

  const getSelectionState = () => {
    if (selectedProfiles.size === 0) {
      return 'none'
    } else if (selectedProfiles.size === profileItems.length) {
      return 'all'
    } else {
      return 'partial'
    }
  }

  const deleteSelectedProfiles = useLockFn(async () => {
    if (selectedProfiles.size === 0) return

    try {
      const currentActivating =
        profiles.current && selectedProfiles.has(profiles.current)
          ? [profiles.current]
          : []

      setActivatings((prev) => [...new Set([...prev, ...currentActivating])])

      for (const uid of selectedProfiles) {
        await mutate(() => deleteProfile(uid), {
          id: 'delete-profile',
          errorNotice: false,
        })
      }

      await mutateProfiles()
      await mutateLogs()

      setSelectedProfiles(new Set())
      setBatchMode(false)

      showNotice.success('profiles.page.feedback.notifications.batchDeleted')
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setActivatings([])
    }
  })

  const mode = useThemeMode()
  const isLight = mode === 'light'
  const dividercolor = isLight
    ? 'rgba(0, 0, 0, 0.06)'
    : 'rgba(255, 255, 255, 0.06)'

  const currentProfileUid = profiles.current
  const inspectedItem = useMemo(() => {
    if (profileItems.length === 0) return null
    if (inspectedUid) {
      const matched = profileItems.find((item) => item.uid === inspectedUid)
      if (matched) return matched
    }
    if (currentProfileUid) {
      const active = profileItems.find((item) => item.uid === currentProfileUid)
      if (active) return active
    }
    return profileItems[0] ?? null
  }, [currentProfileUid, inspectedUid, profileItems])

  return (
    <BasePage
      full
      title={t('profiles.page.title')}
      contentStyle={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        overflow: 'hidden',
      }}
      header={
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
          {!batchMode ? (
            <>
              {/* Batch mode toggle button */}
              <IconButton
                size="small"
                color="inherit"
                title={t('profiles.page.batch.title')}
                onClick={toggleBatchMode}
              >
                <CheckBoxOutlineBlankRounded />
              </IconButton>

              <IconButton
                size="small"
                color="inherit"
                title={t('profiles.page.actions.updateAll')}
                onClick={onUpdateAll}
              >
                <RefreshRounded />
              </IconButton>

              <IconButton
                size="small"
                color="inherit"
                title={t('profiles.page.actions.viewRuntimeConfig')}
                onClick={() => configRef.current?.open()}
              >
                <TextSnippetOutlined />
              </IconButton>

              <IconButton
                size="small"
                color="primary"
                title={t('profiles.page.actions.reactivate')}
                onClick={() => onEnhance(true)}
              >
                <LocalFireDepartmentRounded />
              </IconButton>

              {inspectedItem && (
                <IconButton
                  size="small"
                  color={inspectorOpen ? 'primary' : 'inherit'}
                  title={t('profiles.components.menu.editInfo')}
                  onClick={() => setInspectorOpen((prev) => !prev)}
                >
                  <TuneRounded />
                </IconButton>
              )}

              {/* 故障检测和紧急恢复按钮 */}
              {(error || isStale) && (
                <IconButton
                  size="small"
                  color="warning"
                  title={t(
                    'profiles.page.feedback.tooltips.forceRefreshStaleData',
                  )}
                  onClick={onEmergencyRefresh}
                  sx={{
                    animation: 'pulse 2s infinite',
                    '@keyframes pulse': {
                      '0%': { opacity: 1 },
                      '50%': { opacity: 0.5 },
                      '100%': { opacity: 1 },
                    },
                  }}
                >
                  <ClearRounded />
                </IconButton>
              )}
            </>
          ) : (
            <Box sx={{ display: 'flex', alignItems: 'center', gap: 1 }}>
              <IconButton
                size="small"
                color="inherit"
                title={
                  isAllSelected()
                    ? t('profiles.page.batch.actions.deselectAll')
                    : t('profiles.page.batch.actions.selectAll')
                }
                onClick={
                  isAllSelected() ? clearAllSelections : selectAllProfiles
                }
              >
                {getSelectionState() === 'all' ? (
                  <CheckBoxRounded />
                ) : getSelectionState() === 'partial' ? (
                  <IndeterminateCheckBoxRounded />
                ) : (
                  <CheckBoxOutlineBlankRounded />
                )}
              </IconButton>
              <IconButton
                size="small"
                color="error"
                title={t('profiles.page.batch.actions.delete')}
                onClick={() => setBatchDeleteConfirmOpen(true)}
                disabled={selectedProfiles.size === 0}
              >
                <DeleteRounded />
              </IconButton>
              <Button size="small" variant="outlined" onClick={toggleBatchMode}>
                {t('profiles.page.batch.actions.done')}
              </Button>
              <Box
                sx={{ flex: 1, textAlign: 'right', color: 'text.secondary' }}
              >
                {t('profiles.page.batch.summary.selected')}{' '}
                {selectedProfiles.size} {t('profiles.page.batch.summary.items')}
              </Box>
            </Box>
          )}
        </Box>
      }
    >
      <Box
        sx={{
          mx: 2,
          mt: 1.5,
          mb: 1.25,
          p: 1.25,
          borderRadius: 'var(--cs-radius-md)',
          bgcolor: 'var(--cs-surface)',
          border: '1px solid var(--cs-border-subtle)',
          boxShadow: 'var(--cs-shadow-card)',
          flexShrink: 0,
        }}
      >
        <Stack
          direction="row"
          spacing={1}
          sx={{
            display: 'flex',
            alignItems: 'center',
          }}
        >
          <BaseStyledTextField
            value={url}
            variant="outlined"
            onChange={(e) => setUrl(e.target.value)}
            onKeyDown={(event) => {
              if (event.key !== 'Enter' || event.nativeEvent.isComposing) {
                return
              }
              if (!url || loading) {
                return
              }
              event.preventDefault()
              void onImport()
            }}
            placeholder={t('profiles.page.importForm.placeholder')}
            slotProps={{
              input: {
                sx: { pr: 1 },
                endAdornment: !url ? (
                  <IconButton
                    size="small"
                    sx={{ p: 0.5 }}
                    title={t('profiles.page.importForm.actions.paste')}
                    onClick={onCopyLink}
                  >
                    <ContentPasteRounded fontSize="inherit" />
                  </IconButton>
                ) : (
                  <IconButton
                    size="small"
                    sx={{ p: 0.5 }}
                    title={t('shared.actions.clear')}
                    onClick={() => setUrl('')}
                  >
                    <ClearRounded fontSize="inherit" />
                  </IconButton>
                ),
              },
            }}
          />
          <Button
            disabled={!url}
            loading={loading}
            variant="contained"
            size="small"
            sx={{ borderRadius: '8px', px: 2, height: 34, flexShrink: 0 }}
            onClick={onImport}
          >
            {t('profiles.page.actions.import')}
          </Button>
          <Button
            variant="outlined"
            size="small"
            sx={{ borderRadius: '8px', px: 2, height: 34, flexShrink: 0 }}
            onClick={() => viewerRef.current?.create()}
          >
            {t('shared.actions.new')}
          </Button>
          <Box sx={{ display: { xs: 'none', lg: 'inline-flex' } }}>
            <ConsoleBadge
              size="xs"
              tone="neutral"
              label=".yaml / .yml"
              title={t('profiles.page.feedback.errors.onlyYaml')}
            />
          </Box>
        </Stack>
      </Box>

      {(() => {
        const mainProfilesArea = (
          <Box
            sx={{
              px: 2,
              pb: 2,
              flex: 1,
              minHeight: 0,
              overflowY: 'auto',
            }}
          >
            <DragDropProvider
              key={profileDndRevision}
              sensors={[profilePointerSensor, KeyboardSensor]}
              onDragEnd={onDragEnd}
            >
              <Box
                sx={{
                  mb: 2,
                  display: 'grid',
                  overflow: 'hidden',
                  // Up to 4 columns until a column would pass 480px, then more; 24px is the 3 gaps from `gap: 1`.
                  gridTemplateColumns:
                    'repeat(auto-fill, minmax(clamp(260px, calc((100% - 24px) / 4), 480px), 1fr))',
                  gap: 1.25,
                }}
              >
                {profileItems.map((item, index) => (
                  <ProfileItem
                    key={item.uid}
                    id={item.uid!}
                    index={index}
                    selected={
                      (profileSwitch?.profile ?? profiles.current) === item.uid
                    }
                    activating={
                      activatings.includes(item.uid!) ||
                      Boolean(
                        profileSwitch?.showProgress &&
                          profileSwitch.profile === item.uid,
                      )
                    }
                    itemData={item}
                    timerUpdateRevision={timerRevisions.get(item.uid!) ?? 0}
                    completedUpdateRevision={
                      completedUpdateRevisions.get(item.uid!) ?? 0
                    }
                    mutateProfiles={mutateProfiles}
                    onSelect={onSelect}
                    onEdit={handleItemEdit}
                    onSave={handleItemSave}
                    onDelete={handleItemDelete}
                    batchMode={batchMode}
                    isSelected={selectedProfiles.has(item.uid!)}
                    onSelectionChange={toggleProfileSelection}
                    onInspect={handleInspectProfile}
                    inspected={inspectedItem?.uid === item.uid}
                    onRegisterActions={registerItemActions}
                  />
                ))}
              </Box>
            </DragDropProvider>
            <Divider sx={{ borderColor: dividercolor }} />
            <Box sx={{ mt: 2, mb: 1 }}>
              <Typography
                variant="overline"
                sx={{
                  display: 'block',
                  mb: 1,
                  fontSize: '0.7rem',
                  fontWeight: 700,
                  letterSpacing: '0.07em',
                  color: 'text.secondary',
                  lineHeight: 1.4,
                }}
              >
                {t('profiles.components.more.global.merge')} &amp;{' '}
                {t('profiles.components.more.global.script')}
              </Typography>
              <Grid container spacing={1.25}>
                <Grid size={{ xs: 12, sm: 6, md: 6, lg: 6 }}>
                  <ProfileMore
                    id="Merge"
                    onSave={async (prev, curr) => {
                      if (prev !== curr) {
                        await onEnhance(false)
                      }
                    }}
                  />
                </Grid>
                <Grid size={{ xs: 12, sm: 6, md: 6, lg: 6 }}>
                  <ProfileMore
                    id="Script"
                    logInfo={chainLogs['Script']}
                    onSave={async (prev, curr) => {
                      if (prev !== curr) {
                        await onEnhance(false)
                      }
                    }}
                  />
                </Grid>
              </Grid>
            </Box>
          </Box>
        )

        const inspectedUidValue = inspectedItem?.uid ?? ''
        return (
          <Box sx={{ flex: 1, minHeight: 0, overflow: 'hidden' }}>
            <ConsoleMasterDetail
              mainPane={mainProfilesArea}
              inspectorOpen={inspectorOpen && Boolean(inspectedItem)}
              inspectorTitle={inspectedItem?.name ?? t('profiles.page.title')}
              inspectorWidth="narrow"
              onCloseInspector={() => setInspectorOpen(false)}
              inspector={
                <ProfileInspector
                  item={inspectedItem}
                  isActive={
                    Boolean(inspectedUidValue) &&
                    (profileSwitch?.profile ?? profiles.current) ===
                      inspectedUidValue
                  }
                  isUpdating={
                    Boolean(inspectedUidValue) &&
                    loadingCache.has(inspectedUidValue)
                  }
                  timerUpdateRevision={
                    timerRevisions.get(inspectedUidValue) ?? 0
                  }
                  completedUpdateRevision={
                    completedUpdateRevisions.get(inspectedUidValue) ?? 0
                  }
                  onAction={dispatchItemAction}
                />
              }
            />
          </Box>
        )
      })()}

      <BaseDialog
        title={t('profiles.modals.confirmDelete.title')}
        open={batchDeleteConfirmOpen}
        okBtn={t('shared.actions.confirm')}
        cancelBtn={t('shared.actions.cancel')}
        contentSx={{ width: { xs: 320, sm: 420 } }}
        onCancel={() => setBatchDeleteConfirmOpen(false)}
        onClose={() => setBatchDeleteConfirmOpen(false)}
        onOk={() => {
          setBatchDeleteConfirmOpen(false)
          void deleteSelectedProfiles()
        }}
      >
        <Typography variant="body2">
          {t('profiles.modals.confirmDelete.message')} ({selectedProfiles.size})
        </Typography>
      </BaseDialog>

      <ProfileViewer
        ref={viewerRef}
        onChange={async (isActivating) => {
          mutateProfiles()
          if (isActivating) {
            await onEnhance(false)
          }
        }}
      />
      <ConfigViewer ref={configRef} />
    </BasePage>
  )
}

export default ProfilePage
