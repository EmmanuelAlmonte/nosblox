import { InternetPlaytestPanel } from '../components/JoinTimingReport';
import { StoragePanel } from '../components/StorageBreakdown';
import { SupportActivityPanel } from '../components/SupportActivityPanel';
import { mockMode } from '../features';

export default function ProfileTools({ readJoinTimings }: { readJoinTimings?: () => readonly number[] }) {
    return <>{!mockMode && <StoragePanel/>}<SupportActivityPanel/>
        {!mockMode && <InternetPlaytestPanel read={readJoinTimings}/>}</>;
}
